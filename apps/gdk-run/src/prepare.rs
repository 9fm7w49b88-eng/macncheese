//! Explicit before-step: no title code runs until preparation completes.
use anyhow::Result;
use std::path::Path;

#[cfg(windows)]
pub fn run(exe: &Path, scan: bool, jobs: Option<usize>) -> Result<()> {
    use anyhow::Context;
    let cfg = gdk_core::Config::load()?;
    let bytes = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    // Match the loader's content key without mapping or patching the image.
    let hash = blake3::hash(&bytes).to_hex();
    drop(bytes);
    gdk_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    if scan {
        crate::translate::warm(
            vec![exe.parent().unwrap_or(Path::new(".")).to_owned()],
            jobs,
        )?;
    }
    println!("Preparing shaders and pipelines; title code has not started.");
    let (total, failed) = gdk_gpu::pipeline::prepare_pipeline_cache(
        cfg.cache_subdir("pipeline-startup")?.join(hash.as_str()),
    )
    .map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        failed == 0,
        "{failed} of {total} known pipelines could not be prepared; see compilation errors"
    );
    if total == 0 {
        println!(
            "No recorded pipeline combinations yet. The first play session records them for future preparation."
        );
    }
    println!("Preparation complete: {total} known pipelines. Persistent cache writes finished.");
    Ok(())
}

#[cfg(not(windows))]
pub fn run(exe: &Path, scan: bool, jobs: Option<usize>) -> Result<()> {
    let _ = (exe, scan, jobs);
    anyhow::bail!("prepare needs a Windows host (on macOS, use tools/macos/run.sh)")
}
