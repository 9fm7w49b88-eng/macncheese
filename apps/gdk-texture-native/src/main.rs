//! Local native detiling worker. Only the generic texture layout and bytes
//! are transferred; no persistent texture data is written.
use gdk_formats::texture::{Desc, Dimension, Layout, Swizzle};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const LIMIT: usize = 64 << 20;

fn serve(mut stream: TcpStream, token: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    stream.set_nodelay(true)?;
    let mut auth = vec![0; token.len()];
    stream.read_exact(&mut auth)?;
    if auth != token.as_bytes() { return Ok(()); }
    // Authenticated workers may be idle for minutes between large textures.
    stream.set_read_timeout(None)?;
    let mut input = Vec::new();
    let mut output = Vec::new();
    loop {
        let mut header = [0u8; 15 * 4];
        stream.read_exact(&mut header)?;
        let h: Vec<u32> = header.chunks_exact(4).map(|v| u32::from_le_bytes(v.try_into().unwrap())).collect();
        let [w, height, depth, mips, element, block, samples, swizzle, mip, slice, row, image, input_len, output_len, dimension] = h[..] else { return Ok(()) };
        let (input_len, output_len) = (input_len as usize, output_len as usize);
        if dimension == 0 {
            if input_len > LIMIT || output_len != 8 { return Ok(()); }
            input.resize(input_len, 0);
            stream.read_exact(&mut input)?;
            let sum = u64::from_le_bytes(blake3::hash(&input).as_bytes()[..8].try_into().unwrap()) | 1;
            stream.write_all(&[1])?;
            stream.write_all(&sum.to_le_bytes())?;
            continue;
        }
        if input_len > LIMIT || output_len > LIMIT || w > 16384 || height > 16384 || depth > 2048 || mips > 16 { return Ok(()); }
        let dimension = match dimension { 1 => Dimension::Tex1d, 2 => Dimension::Tex2d, 3 => Dimension::Tex3d, _ => return Ok(()) };
        if !matches!(element, 1 | 2 | 4 | 8 | 16) || !matches!(block, 1 | 4) || !matches!(samples, 1 | 2 | 4 | 8) { return Ok(()); }
        let desc = Desc { dimension, width: w, height, depth, mips, element_bytes: element, block, samples, swizzle: Swizzle(swizzle) };
        input.resize(input_len, 0);
        stream.read_exact(&mut input)?;
        output.resize(output_len, 0);
        let ok = Layout::new(&desc).and_then(|l| l.detile(&input, mip, slice, &mut output, row as usize, image as usize)).is_ok();
        stream.write_all(&[u8::from(ok)])?;
        if ok { stream.write_all(&output)?; }
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let ready = args.next().ok_or(std::io::ErrorKind::InvalidInput)?;
    let token = args.next().ok_or(std::io::ErrorKind::InvalidInput)?;
    if token.len() < 16 { return Err(std::io::ErrorKind::InvalidInput.into()); }
    let listener = TcpListener::bind("127.0.0.1:0")?;
    std::fs::write(ready, listener.local_addr()?.port().to_string())?;
    let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for socket in listener.incoming() {
        let Ok(socket) = socket else { continue };
        use std::sync::atomic::Ordering::Relaxed;
        if active.fetch_add(1, Relaxed) >= 12 { active.fetch_sub(1, Relaxed); continue; }
        let token = token.clone();
        let count = active.clone();
        if std::thread::Builder::new().spawn(move || { let _ = serve(socket, &token); count.fetch_sub(1, Relaxed); }).is_err() { active.fetch_sub(1, Relaxed); }
    }
    Ok(())
}
