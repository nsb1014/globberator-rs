//! GLB validation: a structural check in Rust, plus the Khronos validator
//! when Node and tools/node_modules are available.
use gb_gltf::Glb;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Structural checks every GLB we write must pass.
pub fn structural(bytes: &[u8]) -> Vec<String> {
    let mut issues = vec![];
    let glb = match Glb::parse(bytes) { Ok(g) => g, Err(e) => return vec![e.to_string()] };
    let acc = glb.json["accessors"].as_array().map(|a| a.len()).unwrap_or(0);
    for i in 0..acc { if let Err(e) = glb.read(i) { issues.push(format!("accessor {i}: {e}")); } }
    for (mi, m) in glb.json["meshes"].as_array().into_iter().flatten().enumerate() {
        for p in m["primitives"].as_array().into_iter().flatten() {
            let n = p["attributes"]["POSITION"].as_u64().map(|a| glb.json["accessors"][a as usize]["count"].as_u64().unwrap_or(0)).unwrap_or(0);
            if let Some(ia) = p["indices"].as_u64() {
                if let Ok((idx, _)) = glb.read(ia as usize) {
                    if idx.iter().any(|&i| i as u64 >= n) { issues.push(format!("mesh {mi}: index out of range")); }
                    if idx.len() % 3 != 0 { issues.push(format!("mesh {mi}: index count not a multiple of 3")); }
                }
            }
            if let Some(wa) = p["attributes"]["WEIGHTS_0"].as_u64() {
                if let Ok((w, _)) = glb.read(wa as usize) {
                    if w.chunks(4).any(|c| (c.iter().sum::<f64>() - 1.0).abs() > 2e-3) { issues.push(format!("mesh {mi}: weights not normalised")); }
                }
            }
        }
    }
    issues
}

fn tools_dir() -> Option<PathBuf> {
    let mut cands = vec![];
    if let Ok(d) = std::env::var("GLOBBERATOR_TOOLS") { cands.push(PathBuf::from(d)); }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() { cands.push(anc.join("tools")); }
    }
    cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools"));
    cands.into_iter().find(|d| d.join("node_modules/gltf-validator").exists())
}

/// Khronos validator on a written file (None when unavailable).
pub fn khronos(path: &Path) -> Option<Value> {
    let dir = tools_dir()?;
    let out = std::process::Command::new("node").arg(dir.join("validate.mjs")).arg(path).output().ok()?;
    if !out.status.success() { return Some(json!({"errors": 1, "warnings": 0, "messages": [String::from_utf8_lossy(&out.stderr).to_string()]})); }
    serde_json::from_slice(&out.stdout).ok()
}

/// Validate bytes: structural always, Khronos if available.
pub fn validate_bytes(bytes: &[u8], name: &str) -> Value {
    let issues = structural(bytes);
    let tmp = std::env::temp_dir().join(format!("gbv-{}-{name}", std::process::id()));
    let kh = std::fs::write(&tmp, bytes).ok().and_then(|_| khronos(&tmp));
    let _ = std::fs::remove_file(&tmp);
    match kh {
        Some(mut v) => {
            if !issues.is_empty() {
                v["errors"] = json!(v["errors"].as_u64().unwrap_or(0) + issues.len() as u64);
                let msgs = v["messages"].as_array_mut().unwrap();
                for i in issues { msgs.push(json!(format!("error STRUCTURE: {i}"))); }
            }
            v
        }
        None => json!({"validator": "structural only (Khronos validator unavailable: cd tools && npm install)", "errors": issues.len(), "warnings": 0, "infos": 0, "messages": issues}),
    }
}
