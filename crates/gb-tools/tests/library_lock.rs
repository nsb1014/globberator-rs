//! Finalised library data must not change by accident.
//!
//! `library/LOCK.json` holds a SHA-256 for every file under `library/`. This
//! test fails if a file is changed, added or removed. To change the library on
//! purpose, regenerate the lock and commit it with the change:
//!
//! ```sh
//! GB_UPDATE_LOCK=1 cargo test --release -p gb-tools --test library_lock
//! ```
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn files(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { files(&p, root, out) } else if p.file_name().unwrap() != "LOCK.json" { out.push(p) }
    }
}

#[test]
fn library_matches_lock() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library");
    let mut paths = vec![];
    files(&root, &root, &mut paths);
    let now: BTreeMap<String, String> = paths.iter().map(|p| {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let hash = Sha256::digest(std::fs::read(p).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        (rel, hash)
    }).collect();
    let lock_path = root.join("LOCK.json");
    if std::env::var_os("GB_UPDATE_LOCK").is_some() {
        std::fs::write(&lock_path, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
        return;
    }
    let locked: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(&lock_path).expect("library/LOCK.json is missing")).unwrap();
    let mut diff = vec![];
    for (k, v) in &locked {
        match now.get(k) { None => diff.push(format!("removed  {k}")), Some(h) if h != v => diff.push(format!("changed  {k}")), _ => {} }
    }
    for k in now.keys().filter(|k| !locked.contains_key(*k)) { diff.push(format!("added    {k}")) }
    assert!(diff.is_empty(), "library differs from library/LOCK.json:\n  {}\nIf intended, regenerate the lock (see crates/gb-tools/tests/library_lock.rs).", diff.join("\n  "));
}
