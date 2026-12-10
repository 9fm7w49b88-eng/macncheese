//! Full-content texture checksums and bounded worker pool.
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    /// Bounded scratch for safe kernel reads.
    static CHECK_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn checksum_v3() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MACBOX_METAL_CHECKSUM_V3").as_deref() == Ok("1"))
}

pub(super) static CHECK_DIRECT_BYTES: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECK_KERNEL_BYTES: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECK_KERNEL_CALLS: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECK_KERNEL_NS: AtomicU64 = AtomicU64::new(0);
pub(super) static CHECK_HASH_NS: AtomicU64 = AtomicU64::new(0);

/// Separate, bounded workers for full-content checks. This pool avoids doing
/// every safe memory read/hash serially on the recording thread, and does not
/// grow the detiler's per-worker staging buffers.
pub(super) fn checksum_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        // Leave two logical CPUs for Wine's title/frame threads while letting
        // large texture checks use the M-series performance cores in parallel.
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get().saturating_sub(2).clamp(2, 12));
        rayon::ThreadPoolBuilder::new().num_threads(workers)
            .thread_name(|i| format!("gdk-texture-check-{i}"))
            .build()
            .map(|pool| {
                tracing::info!(workers, "texture checksum workers ready");
                pool
            })
            .map_err(|error| tracing::warn!(%error, "texture checks use serial fallback"))
            .ok()
    }).as_ref()
}

/// Fast content hash of a subresource's tiled bytes: `1` if every byte is 0,
/// else `(hash | 2)` (never 0 or 1).
pub(super) fn hash_bytes(bytes: &[u8]) -> u64 {
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut h0 = 0xcbf2_9ce4_8422_2325u64;
    let mut h1 = 0xaf63_dc4c_8601_ec8cu64;
    let mut h2 = 0x9e37_79b9_7f4a_7c15u64;
    let mut h3 = 0x517c_c1b7_2722_0a95u64;
    let mut nz = 0u64;
    let mut blocks = bytes.chunks_exact(32);
    for b in &mut blocks {
        let w0 = u64::from_le_bytes(b[0..8].try_into().unwrap());
        let w1 = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let w2 = u64::from_le_bytes(b[16..24].try_into().unwrap());
        let w3 = u64::from_le_bytes(b[24..32].try_into().unwrap());
        nz |= w0 | w1 | w2 | w3;
        h0 = (h0 ^ w0).wrapping_mul(PRIME);
        h1 = (h1 ^ w1).wrapping_mul(PRIME);
        h2 = (h2 ^ w2).wrapping_mul(PRIME);
        h3 = (h3 ^ w3).wrapping_mul(PRIME);
    }
    let mut h = ((h0 ^ h1.rotate_left(17)).wrapping_mul(PRIME) ^ h2.rotate_left(31)).wrapping_mul(PRIME) ^ h3.rotate_left(47);
    let mut tail = blocks.remainder().chunks_exact(8);
    for c in &mut tail {
        let w = u64::from_le_bytes(c.try_into().unwrap());
        nz |= w;
        h = (h ^ w).wrapping_mul(PRIME);
    }
    for &b in tail.remainder() {
        nz |= u64::from(b);
        h = (h ^ u64::from(b)).wrapping_mul(PRIME);
    }
    if nz == 0 { 1 } else { h | 4 }
}

// Experimental noncryptographic checksum using the existing full-byte
// subresource hash. Fixed chunks make direct and kernel-copy results equal.
pub(super) const CHECK_V4_CHUNK: usize = 4 << 20;
fn checksum_v4() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MACBOX_METAL_CHECKSUM_V4").as_deref() == Ok("1"))
}
pub(super) fn v4_mix(state: u64, bytes: &[u8]) -> u64 {
    (state ^ hash_bytes(bytes)).rotate_left(27).wrapping_mul(0x9e37_79b1_85eb_ca87)
}
pub(super) fn v4_finish(state: u64, len: usize) -> u64 {
    let mut h = state ^ len as u64;
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    (h ^ (h >> 33)) | 2
}
pub(super) const CHECK_V4_SEED: u64 = 0x243f_6a88_85a3_08d3;
pub(super) fn v4_sum(bytes: &[u8]) -> u64 {
    v4_finish(bytes.chunks(CHECK_V4_CHUNK).fold(CHECK_V4_SEED, v4_mix), bytes.len())
}

/// Check every byte, directly in pinned memory or through a safe kernel copy.
/// Sampling only one word per
/// 256 bytes missed small streaming updates forever, including short tails.
pub(super) fn full_content_sum(at: usize, len: usize) -> u64 {
    // Reuse the same lifetime guard as direct detiling. A reservation cannot
    // be released while hashed; arbitrary title pointers keep the safe kernel
    // copy below. No content sampling or weaker hash is introduced.
    let timed = checksum_v3() && super::super::queue::stats_timing_on();
    let direct = crate::watch::with_metal_physical_read(at, len, |pinned| {
        if !pinned { return None; }
        // SAFETY: the shared reservation guard covers this entire committed
        // range and remains held for the complete read, as in direct detiling.
        let start = timed.then(std::time::Instant::now);
        let sum = content_sum(unsafe { std::slice::from_raw_parts(at as *const u8, len) });
        if let Some(start) = start {
            CHECK_DIRECT_BYTES.fetch_add(len as u64, Ordering::Relaxed);
            CHECK_HASH_NS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        Some(sum)
    });
    if let Some(sum) = direct { return sum; }
    // Fewer Wine kernel crossings, with bounded scratch per worker.
    // Streaming BLAKE3 is independent of chunk boundaries.
    let v4 = checksum_v4();
    let chunk = if v4 || checksum_v3() { CHECK_V4_CHUNK } else { 1 << 20 };
    CHECK_SCRATCH.with(|buf| {
        let mut bytes = buf.borrow_mut();
        let needed = len.min(chunk);
        if bytes.len() < needed { bytes.resize(needed, 0); }
        let mut hash = blake3::Hasher::new();
        let mut fast = CHECK_V4_SEED;
        for offset in (0..len).step_by(chunk) {
            let n = (len - offset).min(chunk);
            let Some(source) = at.checked_add(offset) else { return 1 };
            let start = timed.then(std::time::Instant::now);
            let ok = crate::host::read_into(source as *const u8, &mut bytes[..n]);
            if let Some(start) = start {
                CHECK_KERNEL_CALLS.fetch_add(1, Ordering::Relaxed);
                CHECK_KERNEL_NS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
                if ok { CHECK_KERNEL_BYTES.fetch_add(n as u64, Ordering::Relaxed); }
            }
            if !ok { return 1; }
            let start = timed.then(std::time::Instant::now);
            if v4 { fast = v4_mix(fast, &bytes[..n]); } else { hash.update(&bytes[..n]); }
            if let Some(start) = start {
                CHECK_HASH_NS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }
        }
        if v4 { v4_finish(fast, len) } else { u64::from_le_bytes(hash.finalize().as_bytes()[..8].try_into().unwrap()) | 1 }
    })
}

pub(super) fn content_sum(bytes: &[u8]) -> u64 {
    if checksum_v4() { return v4_sum(bytes); }
    if let Some(sum) = super::super::native_texture::content_sum(bytes) { return sum; }
    u64::from_le_bytes(blake3::hash(bytes).as_bytes()[..8].try_into().unwrap()) | 1
}

