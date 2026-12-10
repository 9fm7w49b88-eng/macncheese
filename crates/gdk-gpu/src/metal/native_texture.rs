//! Optional native detiling service, with a per-worker connection and local
//! fallback. Only large single-slice textures are eligible to bound transfer.
use gdk_formats::texture::{Dimension, Layout};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

static DISABLED: AtomicBool = AtomicBool::new(false);
static HASH_CALLS: AtomicU64 = AtomicU64::new(0);
static HASH_BYTES: AtomicU64 = AtomicU64::new(0);
static HASH_NS: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static NS: AtomicU64 = AtomicU64::new(0);
static FAILS: AtomicU64 = AtomicU64::new(0);
thread_local! { static CONNECTION: RefCell<Option<TcpStream>> = const { RefCell::new(None) }; }
fn config() -> Option<&'static (SocketAddr, String)> {
    static CONFIG: OnceLock<Option<(SocketAddr, String)>> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let port: u16 = std::env::var("MACBOX_NATIVE_TEXTURE_PORT").ok()?.parse().ok()?;
        let token = std::env::var("MACBOX_NATIVE_TEXTURE_TOKEN").ok()?;
        Some((SocketAddr::from(([127,0,0,1], port)), token))
    }).as_ref()
}

pub(crate) fn detile(layout: &Layout, tiled: &[u8], mip: u32, slice: u32, linear: &mut [u8], row: usize, image: usize) -> bool {
    if DISABLED.load(Relaxed) { return false; }
    let Some((address, token)) = config() else { return false };
    let d = &layout.desc;
    // Only large, complete 2D subresources. Avoid transmitting a large
    // texture prefix for small mips, and never send more than needed.
    if d.dimension != Dimension::Tex2d || d.depth != 1 || d.samples != 1 || slice != 0 || linear.len() < 2 << 20 || linear.len() > 64 << 20 { return false; }
    let Ok(need) = usize::try_from(layout.bytes_from(mip)) else { return false };
    if need > 64 << 20 || need > linear.len().saturating_mul(2) { return false; }
    let Some(tiled) = tiled.get(..need) else { return false };
    let start = Instant::now();
    let fields = [d.width, d.height, d.depth, d.mips, d.element_bytes, d.block, d.samples, d.swizzle.0, mip, slice, row as u32, image as u32, tiled.len() as u32, linear.len() as u32, 2];
    let ok = request(address, token, fields, tiled, linear);
    if ok { CALLS.fetch_add(1, Relaxed); BYTES.fetch_add(linear.len() as u64, Relaxed); } else { FAILS.fetch_add(1, Relaxed); }
    NS.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    ok
}

/// Full digest, exactly matching the local implementation. Large inputs only.
pub(crate) fn content_sum(bytes: &[u8]) -> Option<u64> {
    if DISABLED.load(Relaxed) || bytes.len() < 2 << 20 || bytes.len() > 64 << 20 { return None; }
    let (address, token) = config()?;
    let start = Instant::now();
    let mut fields = [0u32; 15];
    fields[12] = bytes.len() as u32;
    fields[13] = 8;
    let mut result = [0; 8];
    let ok = request(address, token, fields, bytes, &mut result);
    HASH_NS.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    if ok {
        HASH_CALLS.fetch_add(1, Relaxed);
        HASH_BYTES.fetch_add(bytes.len() as u64, Relaxed);
        Some(u64::from_le_bytes(result))
    } else {
        FAILS.fetch_add(1, Relaxed);
        None
    }
}

fn request(address: &SocketAddr, token: &str, fields: [u32; 15], input: &[u8], output: &mut [u8]) -> bool {
    CONNECTION.with(|cell| {
        let mut connection = cell.borrow_mut();
        let result = (|| -> std::io::Result<bool> {
            if connection.is_none() {
                let mut s = TcpStream::connect_timeout(address, Duration::from_millis(250))?;
                s.set_read_timeout(Some(Duration::from_secs(2)))?;
                s.set_write_timeout(Some(Duration::from_secs(2)))?;
                s.set_nodelay(true)?;
                s.write_all(token.as_bytes())?;
                *connection = Some(s);
            }
            let s = connection.as_mut().unwrap();
            let mut header = [0u8; 60];
            for (dst, n) in header.chunks_exact_mut(4).zip(fields) { dst.copy_from_slice(&n.to_le_bytes()); }
            s.write_all(&header)?;
            s.write_all(input)?;
            let mut status = [0];
            s.read_exact(&mut status)?;
            if status[0] != 1 { return Ok(false); }
            s.read_exact(output)?;
            Ok(true)
        })();
        if result.is_err() {
            *connection = None;
            if !DISABLED.swap(true, Relaxed) { tracing::warn!("native texture connection failed; using local processing for the rest of the run"); }
        }
        result.unwrap_or(false)
    })
}

pub(crate) fn stats(frames: f64) -> String {
    format!("native_calls={} native_mib={:.1} native_ms={:.2} native_fallback={} native_hash_calls={} native_hash_mib={:.1} native_hash_ms={:.2}", CALLS.swap(0, Relaxed), BYTES.swap(0, Relaxed) as f64 / 1048576.0, NS.swap(0, Relaxed) as f64 / 1e6 / frames.max(1.0), FAILS.swap(0, Relaxed), HASH_CALLS.swap(0, Relaxed), HASH_BYTES.swap(0, Relaxed) as f64 / 1048576.0, HASH_NS.swap(0, Relaxed) as f64 / 1e6 / frames.max(1.0))
}
