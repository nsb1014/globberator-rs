//! Part library (library/parts/*.json) location and loading.
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::PathBuf;

/// The repository root holding `library/` (env GLOBBERATOR_HOME, the exe's ancestors, or the source tree).
pub fn home() -> PathBuf {
    if let Ok(d) = std::env::var("GLOBBERATOR_HOME") { return PathBuf::from(d); }
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors() { if a.join("library/parts").is_dir() { return a.to_path_buf(); } }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn load_specs() -> Result<Vec<Value>> {
    let dir = home().join("library/parts");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map_err(|e| anyhow!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    files.iter().map(|f| Ok(serde_json::from_str(&std::fs::read_to_string(f)?)?)).collect()
}
