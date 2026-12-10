//! Opt-in snapshots of intermediate render images. F8 or an external `trigger`
//! file selects one frame; GPU readbacks are written by a separate CPU worker.
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use super::{
    SharedBuffer, Stream, format,
    texture::{self, MetalTexture},
};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
}

#[derive(Default)]
struct Selection {
    frame: Option<u64>,
    key_down: bool,
    active: bool,
    sequence: u32,
    bytes: usize,
    limit_hit: bool,
    upscale_seen: bool,
}
static SELECTION: Mutex<Selection> = Mutex::new(Selection {
    frame: None,
    key_down: false,
    active: false,
    sequence: 0,
    bytes: 0,
    limit_hit: false,
    upscale_seen: false,
});

fn directory() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        if !crate::switch::on("MACBOX_METAL_PASS_CAPTURE") { return None; }
        let p = crate::capture::folder()?.clone();
        if let Err(error) = gdk_core::ensure_outside_repo(&p.join("capture.bin")) {
            tracing::warn!(%error, "Metal pass capture refused");
            return None;
        }
        std::fs::create_dir_all(&p).ok()?;
        tracing::info!(path = %p.display(), "Metal pass capture ready: press F8 while the artifact is visible");
        Some(p)
    }).as_ref()
}

/// Only checks input once per frame, and never opens files in normal builds.
pub(crate) fn active() -> bool {
    let Some(dir) = directory() else { return false };
    let frame = crate::queue::presented() + 1;
    let mut s = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
    if s.frame != Some(frame) {
        // SAFETY: documented user32 query, no pointers or mutable state passed.
        let down = unsafe { GetAsyncKeyState(0x77) } < 0; // VK_F8
        let trigger = std::fs::remove_file(dir.join("trigger")).is_ok();
        s.active = (down && !s.key_down) || trigger;
        s.frame = Some(frame);
        s.key_down = down;
        s.sequence = 0;
        s.bytes = 0;
        s.limit_hit = false;
        s.upscale_seen = false;
        if s.active {
            tracing::info!(
                frame,
                "Metal pass capture started; readbacks add synchronization to this frame"
            );
        }
    }
    s.active
}

pub(crate) struct Readback {
    buffer: SharedBuffer,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pitch: usize,
    len: usize,
    dxgi: u32,
    name: String,
    queued: AtomicBool,
    claimed: AtomicBool,
}

impl Drop for Readback {
    fn drop(&mut self) {
        if let Some(m) = super::metal() {
            m.release(self.buffer.handle);
        }
    }
}

impl Readback {
    #[cfg(test)]
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
    /// Records a snapshot at this exact stream position. The caller retains the
    /// source until GPU completion and calls `complete` only after that point.
    pub(crate) fn record(
        stream: &mut Stream,
        t: &MetalTexture,
        level: u32,
        slice: u32,
        name: String,
    ) -> Option<Arc<Self>> {
        if t.samples != 1 || t.kind != texture::kind::TWO || level >= t.mips || slice != 0 {
            return None;
        }
        let (width, height) = ((t.width >> level).max(1), (t.height >> level).max(1));
        let dxgi = if format::has_depth(t.format) {
            41
        } else {
            crate::resource::pc_format(t.console_format)
        };
        Self::record_parts(stream, t.handle, dxgi, [width, height], level, slice, name)
    }

    pub(crate) fn record_parts(
        stream: &mut Stream,
        handle: u64,
        dxgi: u32,
        size: [u32; 2],
        level: u32,
        slice: u32,
        name: String,
    ) -> Option<Arc<Self>> {
        let [width, height] = size;
        let (texel, block) = crate::resource::element(dxgi)?;
        if block != 1 {
            return None;
        }
        let pitch = (width as usize * texel as usize).next_multiple_of(256);
        let len = pitch.checked_mul(height as usize)?;
        let buffer = super::metal()?.new_buffer_unzeroed(len)?;
        stream.barrier();
        stream.download(
            handle,
            level,
            slice,
            [0; 3],
            [width, height, 1],
            buffer.handle,
            0,
            pitch as u64,
            len as u64,
        );
        Some(Arc::new(Self {
            buffer,
            width,
            height,
            pitch,
            len,
            dxgi,
            name,
            queued: AtomicBool::new(false),
            claimed: AtomicBool::new(false),
        }))
    }

    /// Caller must have waited for the submission that recorded this copy.
    pub(crate) unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: the owned buffer spans `len`, and the caller guarantees GPU completion.
        unsafe { std::slice::from_raw_parts(self.buffer.cpu as *const u8, self.len) }
    }

    pub(crate) fn complete(self: &Arc<Self>) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        static WRITER: OnceLock<mpsc::Sender<Arc<Readback>>> = OnceLock::new();
        let writer = WRITER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Arc<Readback>>();
            std::thread::Builder::new()
                .name("metal-pass-captures".into())
                .spawn(move || {
                    for image in rx {
                        // SAFETY: only completed submissions enqueue readbacks.
                        let rows = unsafe { image.bytes() };
                        crate::capture::save_metal_image(
                            &image.name,
                            image.dxgi,
                            image.width,
                            image.height,
                            image.pitch,
                            rows,
                        );
                    }
                })
                .expect("capture writer thread");
            tx
        });
        let _ = writer.send(self.clone());
    }
}

/// Each submitted snapshot gets its own buffer, so replayed command lists
/// cannot overwrite pixels while the CPU worker reads an earlier snapshot.
/// On later replays, remove only the diagnostic download commands. Names carry
/// submission order as well as command offset (recording can be multithreaded).
pub(crate) fn prepare<'a>(
    words: &mut Vec<u64>,
    templates: impl Iterator<Item = &'a Arc<Readback>>,
    sequence: u64,
) -> Vec<Arc<Readback>> {
    let templates: std::collections::HashMap<_, _> =
        templates.map(|t| (t.buffer.handle, t)).collect();
    if templates.is_empty() {
        return Vec::new();
    }
    let mut rewritten = Vec::with_capacity(words.len());
    let mut snapshots = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let len = ((words[at] >> 16) & 0xffff) as usize;
        if len == 0 || at + len > words.len() {
            rewritten.extend_from_slice(&words[at..]);
            break;
        }
        let template = (words[at] & 0xffff == super::stream::Kind::Download as u64 && len == 14)
            .then(|| templates.get(&words[at + 10]))
            .flatten();
        if let Some(t) = template {
            if !t.claimed.swap(true, Ordering::AcqRel) {
                if let Some(buffer) = super::metal().and_then(|m| m.new_buffer_unzeroed(t.len)) {
                    let start = rewritten.len();
                    rewritten.extend_from_slice(&words[at..at + len]);
                    rewritten[start + 10] = buffer.handle;
                    snapshots.push(Arc::new(Readback {
                        buffer,
                        width: t.width,
                        height: t.height,
                        pitch: t.pitch,
                        len: t.len,
                        dxgi: t.dxgi,
                        name: format!("submit-{sequence:08}-word-{at:06}-{}", t.name),
                        queued: AtomicBool::new(false),
                        claimed: AtomicBool::new(true),
                    }));
                } else {
                    tracing::warn!("Metal pass snapshot allocation failed");
                }
            }
        } else {
            rewritten.extend_from_slice(&words[at..at + len]);
        }
        at += len;
    }
    *words = rewritten;
    snapshots
}

pub(crate) fn snapshot(
    stream: &mut Stream,
    t: &MetalTexture,
    level: u32,
    slice: u32,
    label: &str,
) -> Option<Arc<Readback>> {
    if !active() || !t.target || level >= t.mips || t.samples != 1 || t.kind != texture::kind::TWO {
        return None;
    }
    let name = {
        let mut s = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
        static LATE_ONLY: OnceLock<bool> = OnceLock::new();
        if *LATE_ONLY.get_or_init(|| std::env::var("MACBOX_METAL_PASS_CAPTURE_PHASE").as_deref() == Ok("upscale"))
            && !s.upscale_seen
        {
            if label != "upscale-color-input" { return None; }
            s.upscale_seen = true;
            tracing::info!(frame = s.frame, "Metal pass capture reached upscaler input; recording late passes");
        }
        let dxgi = if format::has_depth(t.format) {
            41
        } else {
            crate::resource::pc_format(t.console_format)
        };
        let (texel, block) = crate::resource::element(dxgi)?;
        if block != 1 {
            return None;
        }
        let row = ((t.width >> level).max(1) as usize * texel as usize).next_multiple_of(256);
        let size = row.checked_mul((t.height >> level).max(1) as usize)?;
        // Bound diagnostic memory even if an application emits thousands of passes.
        if s.bytes.checked_add(size)? > 512 * 1024 * 1024 || s.sequence >= 512 {
            if !s.limit_hit {
                tracing::warn!(
                    frame = s.frame,
                    "Metal pass capture limit reached; frame capture is partial"
                );
            }
            s.limit_hit = true;
            return None;
        }
        s.bytes += size;
        let name = format!(
            "frame-{}-{:04}-{label}-tex{:x}-mip{level}",
            s.frame?, s.sequence, t.handle
        );
        s.sequence += 1;
        name
    };
    Readback::record(stream, t, level, slice, name)
}
