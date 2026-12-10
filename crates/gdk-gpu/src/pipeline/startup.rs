//! Replays previously used descriptions before title code starts. Only runtime
//! cache data lives here; descriptions contain no process addresses.
use super::{
    Shader,
    host::cache::SavedState,
    make::{self, Pending},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

static DIR: OnceLock<PathBuf> = OnceLock::new();
static WARM: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

#[derive(Serialize, Deserialize)]
struct Recipe {
    version: u32,
    stages: Vec<(String, String)>,
    graphics: Option<SavedState>,
}

/// Reuse the actual live objects built by warmup, not merely their disk blobs.
pub(super) fn reuse(p: Pending) -> Arc<Pending> {
    WARM.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|warm| warm.get(&p.key))
        .cloned()
        .unwrap_or_else(|| Arc::new(p))
}

/// Called once on first use, before translation releases container memory.
/// Shader containers were spilled at creation, including early compilations.
pub(super) fn note(p: &Pending, shaders: &[Arc<Shader>]) {
    let Some(dir) = DIR.get() else { return };
    if WARM
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|warm| warm.contains_key(&p.key))
    {
        return;
    }
    if shaders.is_empty()
        || shaders
            .iter()
            .any(|s| s.options.is_some() || s.spilled.get().is_none())
    {
        return; // specialised builder forms are rebuilt through their own path
    }
    let recipe = Recipe {
        version: 1,
        stages: shaders
            .iter()
            .map(|s| {
                (
                    s.stage.to_owned(),
                    blake3::Hash::from(s.full_hash).to_hex().to_string(),
                )
            })
            .collect(),
        graphics: p.graphics.as_ref().map(|g| g.saved()),
    };
    let result = toml::to_string(&recipe)
        .map_err(std::io::Error::other)
        .and_then(|data| write_recipe(&dir.join(format!("{}.toml", p.key)), data.as_bytes()));
    if let Err(error) = result {
        tracing::warn!(%error, "startup pipeline description not saved");
    }
}

fn write_recipe(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    static WRITER: Mutex<()> = Mutex::new(());
    let _held = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn stage(s: &str) -> Option<&'static str> {
    Some(match s {
        "vertex" => "vertex",
        "pixel" => "pixel",
        "compute" => "compute",
        "mesh" => "mesh",
        "amplification" => "amplification",
        "geometry" => "geometry",
        "hull" => "hull",
        "domain" => "domain",
        _ => return None,
    })
}

fn restore(recipe: Recipe, containers: &std::path::Path) -> Option<Pending> {
    if recipe.version != 1 || recipe.stages.is_empty() || recipe.stages.len() > 7 {
        return None;
    }
    let shaders = recipe
        .stages
        .into_iter()
        .map(|(s, hex)| {
            let stage = stage(&s)?;
            let hash = blake3::Hash::from_hex(&hex).ok()?;
            let bytes = crate::read_file(&super::spill_path(containers, hash.as_bytes())).ok()?;
            if blake3::hash(&bytes) != hash {
                return None;
            }
            // Intern shared shader containers across all restored pipelines, just
            // as creation does, so translation and memory are shared too.
            Some(super::shader(stage, &bytes))
        })
        .collect::<Option<Vec<_>>>()?;
    let graphics = match recipe.graphics {
        Some(state) => Some(state.restore()?),
        None => None,
    };
    Some(Pending::new(shaders, graphics, super::skip_hashes()))
}

/// Set up a per-executable cache and wait for every known pipeline before
/// executing title code. Missing/corrupt entries are rebuilt at first use.
pub(super) fn warmup(dir: PathBuf) -> Result<(usize, usize), String> {
    if std::env::var("MACBOX_PIPELINE_STARTUP").as_deref() == Ok("0") {
        return Ok((0, 0));
    }
    // `prepare --launch` has already built and retained these objects in this
    // process. Starting title code must not compile them a second time.
    if DIR.get().is_some() {
        let warm = WARM.lock().unwrap_or_else(|e| e.into_inner());
        return Ok((warm.as_ref().map_or(0, HashMap::len), 0));
    }
    crate::make_dir(&dir).map_err(|e| e.to_string())?;
    let containers = super::SPILL_DIR
        .get_or_init(|| dir.join("containers"))
        .clone();
    crate::make_dir(&containers).map_err(|e| e.to_string())?;
    // Set before the title creates any shader, even on a cold first run.
    let _ = super::SPILL_DIR.set(containers.clone());
    let _ = DIR.set(dir.clone());
    let began = std::time::Instant::now();
    let mut warm = HashMap::new();
    let mut rejected = 0;
    let files = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    for file in files.flatten() {
        let path = file.path();
        if path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let pending = crate::read_file(&path)
            .ok()
            .filter(|b| b.len() <= 64 * 1024)
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| toml::from_str::<Recipe>(&s).ok())
            .and_then(|r| restore(r, &containers));
        let Some(p) = pending.filter(|p| path.file_stem().and_then(|s| s.to_str()) == Some(&p.key))
        else {
            rejected += 1;
            continue;
        };
        let p = Arc::new(p);
        make::begin(&p);
        warm.insert(p.key.clone(), p);
    }
    let total = warm.len();
    println!("pipeline warmup: {total} known pipelines ({rejected} entries ignored)");
    let mut complete: usize = 0;
    let mut failed = 0;
    for p in warm.values() {
        make::wait_complete(p);
        failed += usize::from(make::state(p) != Some(true));
        complete += 1;
        if complete.is_multiple_of(100) || complete == total {
            println!("pipeline warmup: {complete}/{total} completed, {failed} unavailable");
        }
    }
    // Do not retain refused entries: a missing container/changed translator
    // must not suppress a valid pipeline created later by the title.
    warm.retain(|_, p| make::state(p) == Some(true));
    *WARM.lock().unwrap_or_else(|e| e.into_inner()) = Some(warm);
    tracing::info!(
        total,
        failed,
        rejected,
        ms = began.elapsed().as_millis() as u64,
        "startup pipeline warmup finished"
    );
    Ok((total, failed))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creation_reuses_the_live_pipeline_from_startup() {
        let pending = || {
            Pending::new(
                vec![Arc::new(Shader::new("compute", b"synthetic-startup-reuse"))],
                None,
                &[],
            )
        };
        let built = Arc::new(pending());
        let previous = WARM
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(HashMap::from([(built.key.clone(), built.clone())]));
        let reused = reuse(pending());
        assert!(Arc::ptr_eq(&built, &reused));
        *WARM.lock().unwrap_or_else(|e| e.into_inner()) = previous;
    }

    #[test]
    fn damaged_or_unsupported_recipes_are_not_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let recipe = |version, stages| Recipe {
            version,
            stages,
            graphics: None,
        };
        assert!(restore(recipe(2, vec![]), dir.path()).is_none());
        assert!(
            restore(
                recipe(1, vec![("unknown".into(), "../elsewhere".into())]),
                dir.path()
            )
            .is_none()
        );
        assert!(
            restore(
                recipe(1, vec![("compute".into(), "not-a-hash".into())]),
                dir.path()
            )
            .is_none()
        );
        let hash = blake3::hash(b"synthetic-container");
        let path = super::super::spill_path(dir.path(), hash.as_bytes());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"corrupt").unwrap();
        assert!(
            restore(
                recipe(1, vec![("compute".into(), hash.to_hex().to_string())]),
                dir.path()
            )
            .is_none()
        );
        std::fs::write(&path, b"synthetic-container").unwrap();
        let data = toml::to_string(&recipe(
            1,
            vec![("compute".into(), hash.to_hex().to_string())],
        ))
        .unwrap();
        let restored = restore(toml::from_str(&data).unwrap(), dir.path()).unwrap();
        let expected = Pending::new(
            vec![Arc::new(Shader::new("compute", b"synthetic-container"))],
            None,
            &[],
        );
        assert_eq!(restored.key, expected.key);
    }
}
