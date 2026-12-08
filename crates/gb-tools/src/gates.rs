//! The five hard gates (pass/fail) and diagnostics (numbers, no thresholds).
//! Gates are measured on the exported GLB as an engine loads it.
//!   1. valid GLB   2. requested clips exist and loop   3. planted feet neither
//!   slide nor sink   4. no detached or missing geometry   5. deterministic build
use anyhow::Result;
use gb_core::{json as j, math::*, Recipe};
use gb_render::scene::GlbAsset;
use serde_json::{json, Value};
use std::collections::HashMap;

fn gate(name: &str, pass: bool, detail: Value) -> Value { json!({"gate": name, "pass": pass, "detail": detail}) }

fn height(glb: &GlbAsset) -> Result<f64> {
    let s = glb.scene(0, None, 0.0, false)?;
    let (lo, hi) = s.bounds();
    Ok((hi[1] - lo[1]).max(1e-6))
}

/// Gate 2: expected clips present; first and last frames match (relative to root).
fn clips_gate(glb: &GlbAsset, expected: &[String], tol: f64) -> Result<Value> {
    let names = glb.animation_names();
    let missing: Vec<&String> = expected.iter().filter(|n| !names.contains(n)).collect();
    let mut loops = serde_json::Map::new();
    let mut ok = missing.is_empty();
    for n in &names {
        let d = glb.animation_duration(n).unwrap_or(0.0);
        let a = glb.joint_positions(Some(n), 0.0)?;
        let b = glb.joint_positions(Some(n), d)?;
        let root = |v: &[(String, V3)]| v.iter().find(|(k, _)| k == "root").map(|x| x.1).unwrap_or([0.0; 3]);
        let (ra, rb) = (root(&a), root(&b));
        let gap = a.iter().zip(&b).map(|((_, p), (_, q))| len(sub(sub(*p, ra), sub(*q, rb)))).fold(0.0, f64::max);
        let loop_ok = gap <= tol;
        ok &= loop_ok;
        loops.insert(n.clone(), json!({"duration": round_dp(d, 6), "loopGap": round_dp(gap, 6), "pass": loop_ok}));
    }
    Ok(gate("clips exist and loop", ok, json!({"expected": expected, "missing": missing, "clips": loops, "tolerance": tol})))
}

/// Gate 3: socket_<leg> joints (sole points) during stance stay put in the
/// moving ground frame and never go below the ground.
fn feet_gate(glb: &GlbAsset, tol_slide: f64, tol_sink: f64) -> Result<Value> {
    let anims = glb.glb.json["animations"].as_array().cloned().unwrap_or_default();
    let mut ok = true;
    let mut per = serde_json::Map::new();
    let joint_names: Vec<String> = glb.joint_positions(None, 0.0)?.into_iter().map(|(n, _)| n).collect();
    let feet: Vec<String> = joint_names.iter().filter(|n| n.starts_with("socket_") && (n.contains("fore") || n.contains("hind") || n.ends_with("_L") || n.ends_with("_R"))).cloned().collect();
    if feet.is_empty() { return Ok(gate("planted feet neither slide nor sink", true, json!({"note": "no foot sockets: nothing to check"}))); }
    for a in &anims {
        let name = a["name"].as_str().unwrap_or("").to_string();
        let meta = &a["extras"]["globberator"];
        let d = glb.animation_duration(&name).unwrap_or(0.0);
        let speed = j::f(meta, "speed", 0.0);
        let root_motion = meta["rootMotion"].as_bool().unwrap_or(false);
        let events = meta["events"].as_array().cloned().unwrap_or_default();
        let n = ((d * 60.0).round() as usize).max(8);
        let samples: Vec<HashMap<String, V3>> = (0..=n).map(|i| glb.joint_positions(Some(&name), d * i as f64 / n as f64).map(|v| v.into_iter().collect())).collect::<Result<_>>()?;
        let mut clip = serde_json::Map::new();
        for foot in &feet {
            let key = foot.trim_start_matches("socket_");
            // Stance windows from footdown/footup events; none = planted throughout.
            let downs: Vec<f64> = events.iter().filter(|e| e["foot"] == key && e["type"] == "footdown").filter_map(|e| e["phase"].as_f64()).collect();
            let ups: Vec<f64> = events.iter().filter(|e| e["foot"] == key && e["type"] == "footup").filter_map(|e| e["phase"].as_f64()).collect();
            let has_events = events.iter().any(|e| e["type"] == "footdown" || e["type"] == "footup");
            if has_events && downs.is_empty() { continue; }
            let in_stance = |ph: f64| -> bool {
                if !has_events { return true; }
                let (dn, up) = (downs[0], ups.first().copied().unwrap_or(downs[0]));
                // Shrink the window a little at each end: contact begins and ends there.
                let m = 0.02;
                let (a, b) = (dn + m, up - m);
                if a <= b { ph >= a && ph <= b } else { ph >= a || ph <= b }
            };
            let (mut slide, mut sink) = (0f64, 0f64);
            let mut anchor: Option<V3> = None;
            let mut prev_in = false;
            for (i, s) in samples.iter().enumerate() {
                let ph = i as f64 / n as f64;
                let t = d * ph;
                let Some(p) = s.get(foot) else { continue };
                sink = sink.min(p[1]);
                let st = in_stance(ph);
                if st {
                    // In place: ground moves back at `speed`; with root motion the world is fixed.
                    let g = if root_motion { *p } else { add(*p, [0.0, 0.0, speed * t]) };
                    match anchor { Some(a0) if prev_in => slide = slide.max(len(sub(g, a0))), _ => anchor = Some(g) }
                }
                prev_in = st;
            }
            let pass = slide <= tol_slide && -sink <= tol_sink;
            ok &= pass;
            clip.insert(key.to_string(), json!({"slide": round_dp(slide, 5), "sink": round_dp(-sink, 5), "pass": pass}));
        }
        per.insert(name, Value::Object(clip));
    }
    Ok(gate("planted feet neither slide nor sink", ok, json!({"clips": per, "tolerance": {"slide": tol_slide, "sink": tol_sink}})))
}

/// Gate 4: every LOD has geometry; every small connected piece touches the
/// main body; every recipe limb and part owns some vertices in LOD0.
fn geometry_gate(glb: &GlbAsset, recipe: &Recipe, touch: f64) -> Result<Value> {
    let mut ok = true;
    let mut lods = vec![];
    for (li, (_, name)) in glb.mesh_nodes().iter().enumerate() {
        let s = glb.scene(li, None, 0.0, false)?;
        let m = &s.meshes[0];
        let n = m.positions.len() / 3;
        // Weld by position, union-find over triangles.
        let mut weld: HashMap<[u32; 3], usize> = HashMap::new();
        let id: Vec<usize> = (0..n).map(|v| { let k = [m.positions[3 * v].to_bits(), m.positions[3 * v + 1].to_bits(), m.positions[3 * v + 2].to_bits()]; let l = weld.len(); *weld.entry(k).or_insert(l) }).collect();
        let mut parent: Vec<usize> = (0..weld.len()).collect();
        fn find(p: &mut [usize], x: usize) -> usize { let mut r = x; while p[r] != r { r = p[r]; } let mut y = x; while p[y] != r { let nx = p[y]; p[y] = r; y = nx; } r }
        for t in m.indices.chunks_exact(3) {
            let (a, b, c) = (find(&mut parent, id[t[0] as usize]), find(&mut parent, id[t[1] as usize]), find(&mut parent, id[t[2] as usize]));
            parent[b] = a; let c2 = find(&mut parent, c); parent[c2] = a;
        }
        let mut comp: HashMap<usize, Vec<usize>> = HashMap::new();
        for v in 0..n { let r = find(&mut parent, id[v]); comp.entry(r).or_default().push(v); }
        let mut comps: Vec<Vec<usize>> = comp.into_values().collect();
        comps.sort_by_key(|c| std::cmp::Reverse(c.len()));
        let main = &comps[0];
        let cell = touch.max(1e-6);
        let key = |v: usize| ((m.positions[3 * v] as f64 / cell).floor() as i64, (m.positions[3 * v + 1] as f64 / cell).floor() as i64, (m.positions[3 * v + 2] as f64 / cell).floor() as i64);
        let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
        for &v in main { grid.entry(key(v)).or_default().push(v); }
        let mut detached = vec![];
        for c in &comps[1..] {
            let near = c.iter().any(|&v| { let (x, y, z) = key(v); (-1..=1).any(|dx| (-1..=1).any(|dy| (-1..=1).any(|dz| grid.get(&(x + dx, y + dy, z + dz)).is_some_and(|l| l.iter().any(|&u| {
                let d = ((m.positions[3 * v] - m.positions[3 * u]) as f64).hypot((m.positions[3 * v + 1] - m.positions[3 * u + 1]) as f64).hypot((m.positions[3 * v + 2] - m.positions[3 * u + 2]) as f64);
                d <= touch })))) ) });
            if !near { detached.push(c.len()); }
        }
        let empty = m.indices.is_empty();
        ok &= detached.is_empty() && !empty;
        lods.push(json!({"mesh": name, "triangles": m.indices.len() / 3, "pieces": comps.len(), "detachedPieces": detached}));
    }
    // Ownership: each limb/part's bones dominate some LOD0 vertices.
    let skin = &glb.glb.json["skins"][0];
    let jn: Vec<String> = skin["joints"].as_array().map(|a| a.iter().map(|x| glb.glb.json["nodes"][x.as_u64().unwrap() as usize]["name"].as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
    let prim = &glb.glb.json["meshes"][glb.glb.json["nodes"][glb.mesh_nodes()[0].0]["mesh"].as_u64().unwrap() as usize]["primitives"][0];
    let (js, _) = glb.glb.read(prim["attributes"]["JOINTS_0"].as_u64().unwrap() as usize)?;
    let (ws, _) = glb.glb.read(prim["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize)?;
    let mut owned: HashMap<&str, usize> = HashMap::new();
    for v in 0..js.len() / 4 {
        let k = (0..4).max_by(|&a, &b| ws[4 * v + a].partial_cmp(&ws[4 * v + b]).unwrap()).unwrap();
        *owned.entry(jn[js[4 * v + k] as usize].as_str()).or_default() += 1;
    }
    let mut missing = vec![];
    for l in recipe.limbs() {
        let uid = j::s(l, "uid").unwrap_or("");
        if !owned.iter().any(|(b, c)| b.starts_with(&format!("{uid}_")) && *c > 0) { missing.push(uid.to_string()); }
    }
    for p in recipe.parts() {
        // Parts on a host bone (blobs without their own bone) share it: only own-bone parts are checked.
        let uid = j::s(p, "uid").unwrap_or("");
        let has_bone = jn.iter().any(|b| b == uid || b.starts_with(&format!("{uid}_")));
        if has_bone && !owned.iter().any(|(b, c)| (*b == uid || b.starts_with(&format!("{uid}_"))) && *c > 0) { missing.push(uid.to_string()); }
    }
    ok &= missing.is_empty();
    Ok(gate("no detached or missing geometry", ok, json!({"lods": lods, "missingParts": missing, "touchDistance": touch})))
}

/// Run all gates on a built GLB. `rebuilt` is the GLB of a second build (gate 5).
pub fn check(glb_bytes: &[u8], recipe: &Recipe, validation: &Value, rebuilt: Option<&[u8]>) -> Result<Value> {
    let mut gates = vec![];
    let loaded = GlbAsset::load(glb_bytes);
    let errors = validation["errors"].as_u64().unwrap_or(1);
    gates.push(gate("valid GLB", errors == 0 && loaded.is_ok(), json!({"validator": validation["validator"], "errors": errors, "warnings": validation["warnings"], "messages": validation["messages"], "imports": loaded.as_ref().err().map(|e| e.to_string()).unwrap_or_else(|| "ok".into())})));
    if let Ok(glb) = &loaded {
        let h = height(glb)?;
        let expected: Vec<String> = j::arr(recipe.get("expectations"), "clips").iter().filter_map(|v| v.as_str().map(String::from)).collect();
        gates.push(clips_gate(glb, &expected, h * 1e-3)?);
        gates.push(feet_gate(glb, h * 0.01, h * 0.01)?);
        let voxel = j::f(recipe.get("clay"), "voxel", 0.008);
        let mpu = glb.glb.json["scenes"][0]["extras"]["globberator"]["metersPerUnit"].as_f64().unwrap_or(1.0);
        gates.push(geometry_gate(glb, recipe, voxel * mpu * 3.0)?);
    }
    if let Some(b) = rebuilt {
        let same = b == glb_bytes;
        gates.push(gate("deterministic build", same, json!({"bytes": [glb_bytes.len(), b.len()], "identical": same})));
    }
    let pass = gates.iter().all(|g| g["pass"].as_bool() == Some(true));
    Ok(json!({"pass": pass, "gates": gates}))
}

/// Diagnostics: numbers to help locate a problem already seen in a render.
pub fn diagnostics(report: &Value) -> Value {
    let clips: Vec<Value> = report["clips"].as_array().cloned().unwrap_or_default().iter().map(|c| json!({
        "name": c["name"], "type": c["type"], "speedMetersPerSecond": c["speedMetersPerSecond"], "drop": c["drop"],
        "maxReach": c["maxReach"], "clamped": c["clamped"], "legs": c["legs"], "neckReach": c["neckReach"], "noseHeight": c["noseHeight"],
    })).collect();
    json!({
        "clips": clips,
        "lods": report["game"]["lods"], "atlas": report["game"]["atlas"], "bake": report["game"]["texture"], "splitTangents": report["game"]["splitTangents"],
        "metersPerUnit": report["metersPerUnit"], "bounds": report["bounds"], "namingIssues": report["namingIssues"],
        "note": "Diagnostics have no thresholds. Use them to locate a problem seen in a render, never as the reason to call something finished.",
    })
}
