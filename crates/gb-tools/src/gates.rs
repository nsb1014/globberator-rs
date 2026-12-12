//! The five hard gates (pass/fail: a working file), flags (quality findings
//! to review, graded warning or info, never failing) and diagnostics (numbers,
//! no thresholds). Gates are measured on the exported GLB as an engine loads it.
//!   1. valid GLB   2. requested clips exist and loop   3. planted feet neither
//!   slide nor sink   4. no detached or missing geometry   5. deterministic build
use anyhow::Result;
use gb_core::{json as j, math::*, Recipe};
use gb_render::scene::GlbAsset;
use serde_json::{json, Value};
use std::collections::HashMap;

fn gate(name: &str, pass: bool, detail: Value) -> Value { json!({"gate": name, "pass": pass, "detail": detail}) }

/// Body size for tolerances: the height, or half the longest horizontal
/// extent for low, long bodies (a centipede is barely taller than its legs).
fn height(glb: &GlbAsset) -> Result<f64> {
    let s = glb.scene(0, None, 0.0, false)?;
    let (lo, hi) = s.bounds();
    Ok((hi[1] - lo[1]).max(0.5 * (hi[0] - lo[0]).max(hi[2] - lo[2])).max(1e-6))
}

/// Gate 2: expected clips present; looping clips end where they start (relative to root).
fn clips_gate(glb: &GlbAsset, expected: &[String], tol: f64) -> Result<Value> {
    let names = glb.animation_names();
    let missing: Vec<&String> = expected.iter().filter(|n| !names.contains(n)).collect();
    let mut loops = serde_json::Map::new();
    let mut ok = missing.is_empty();
    let anims = glb.glb.json["animations"].as_array().cloned().unwrap_or_default();
    for n in &names {
        // One-shot actions (extras loop: false) need not close.
        let looping = anims.iter().find(|a| a["name"].as_str() == Some(n)).map_or(true, |a| a["extras"]["globberator"]["loop"].as_bool() != Some(false));
        if !looping { loops.insert(n.clone(), json!({"loop": false, "pass": true})); continue; }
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

/// Gate 3: during stance a foot stays put in the moving ground frame and
/// never goes below the ground. A foot with heel and toe markers counts as
/// planted while either one holds the place it had at mid-stance (feet roll
/// heel to toe); without markers its sole socket must hold still.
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
        // Recorded travel (x, y, z, yaw) for clips whose speed changes; else steady `speed`.
        let travel: Vec<[f64; 4]> = meta["travel"].as_array().map(|t| t.iter().filter_map(|r| { let v = j::nums(r); (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]]) }).collect()).unwrap_or_default();
        let n = ((d * 60.0).round() as usize).max(8);
        let samples: Vec<HashMap<String, V3>> = (0..=n).map(|i| glb.joint_positions(Some(&name), d * i as f64 / n as f64).map(|v| v.into_iter().collect())).collect::<Result<_>>()?;
        let ground = |p: V3, t: f64| -> V3 {
            if root_motion { return p; }
            if travel.len() >= 2 {
                let x = clamp(t / d.max(1e-9), 0.0, 1.0) * (travel.len() - 1) as f64;
                let i = (x.floor() as usize).min(travel.len() - 2);
                let f = x - i as f64;
                let r: Vec<f64> = (0..4).map(|k| travel[i][k] + (travel[i + 1][k] - travel[i][k]) * f).collect();
                let (s, c) = r[3].to_radians().sin_cos();
                return [c * p[0] + s * p[2] + r[0], p[1] + r[1], -s * p[0] + c * p[2] + r[2]];
            }
            add(p, [0.0, 0.0, speed * t])
        };
        let mut clip = serde_json::Map::new();
        if meta["grounded"].as_bool() == Some(false) { per.insert(name, json!({"grounded": false})); continue; }
        for foot in &feet {
            let key = foot.trim_start_matches("socket_");
            let has_events = events.iter().any(|e| e["type"] == "footdown" || e["type"] == "footup");
            let mut marks: Vec<(f64, bool)> = events.iter().filter(|e| e["foot"] == key).filter_map(|e| Some((e["phase"].as_f64()?, e["type"] == "footdown"))).collect();
            marks.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let looping = meta["loop"].as_bool() != Some(false);
            // Stance windows from footdown to the next footup, shrunk a little at each
            // end. Loops wrap; one-shot clips run from the start or to the end.
            let mut windows: Vec<(f64, f64)> = vec![];
            if marks.is_empty() { windows.push((0.0, 1.0)); }
            for (i, &(ph, down)) in marks.iter().enumerate() {
                if !down { continue; }
                let next_up = if looping { (1..=marks.len()).map(|k| marks[(i + k) % marks.len()]).find(|m| !m.1).map(|m| m.0) }
                    else { marks[i + 1..].iter().find(|m| !m.1).map(|m| m.0) };
                // Unwrapped: a lift-off before the touchdown is in the next cycle.
                windows.push(match next_up { Some(up) => (ph + 0.02, if up <= ph { up + 1.0 } else { up } - 0.02), None if looping => (ph + 0.02, ph + 0.98), None => (ph + 0.02, 1.0) });
            }
            if !looping { if let Some(first) = marks.first() { if !first.1 { windows.push((0.0, first.0 - 0.02)); } } }
            let window_of = |ph: f64| -> Option<usize> {
                if !has_events { return Some(0); }
                windows.iter().position(|&(a, b)| (ph >= a && ph <= b) || (looping && ph + 1.0 >= a && ph + 1.0 <= b))
            };
            let markers = [format!("contact_{key}_heel"), format!("contact_{key}_toe")];
            let rolling = markers.iter().all(|m| samples[0].contains_key(m));
            let points: Vec<String> = if rolling { markers.to_vec() } else { vec![foot.clone()] };
            let (mut slide, mut sink) = (0f64, 0f64);
            // Group samples by window, anchor each point at the window's middle sample.
            let mut groups: Vec<(usize, Vec<usize>)> = vec![];
            for i in 0..=n {
                let ph = i as f64 / n as f64;
                if let Some(p) = samples[i].get(foot) { sink = sink.min(p[1]); }
                for m in &points { if let Some(p) = samples[i].get(m) { sink = sink.min(p[1]); } }
                let Some(w) = window_of(ph) else { continue };
                match groups.last_mut() { Some(g) if g.0 == w && *g.1.last().unwrap() + 1 == i => g.1.push(i), _ => groups.push((w, vec![i])) }
            }
            for (_, idx) in &groups {
                let mid = idx[idx.len() / 2];
                let anchors: Vec<Option<V3>> = points.iter().map(|m| samples[mid].get(m).map(|p| ground(*p, d * mid as f64 / n as f64))).collect();
                for &i in idx {
                    let t = d * i as f64 / n as f64;
                    let s = points.iter().zip(&anchors).filter_map(|(m, a)| Some(len(sub(ground(*samples[i].get(m)?, t), (*a)?)))).fold(f64::INFINITY, f64::min);
                    if s.is_finite() { slide = slide.max(s); }
                }
            }
            let pass = slide <= tol_slide && -sink <= tol_sink;
            ok &= pass;
            clip.insert(key.to_string(), json!({"slide": round_dp(slide, 5), "sink": round_dp(-sink, 5), "pass": pass, "rolling": rolling}));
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

/// Depth, as a share of body height, from which a clipping event is graded a
/// warning rather than info. Grading orders review; it never fails a check.
pub const CLIP_WARN_DEPTH: f64 = 0.05;
/// Reach past an appendage's root, as a share of height, from which a
/// rest-pose seam is graded a warning rather than info.
pub const REST_WARN_REACH: f64 = 0.10;

/// Range-of-motion grading, set against the strips of the three showcases.
/// Volume change is a share of the part the joint moves: a clean wrist or
/// fin tip changes by about 10%, a hip that reads as a thigh moving under
/// the skin about 13%, and a shoulder whose leg tears out of the chest or a
/// wing root swinging a buried plate out of the thorax 40% and more. A clean
/// 60° knee folds about 4% of its blended surface in the crease.
pub const ROM_INFO_VOLUME: f64 = 0.20;
pub const ROM_WARN_VOLUME: f64 = 0.35;
pub const ROM_INFO_FOLD: f64 = 0.05;
pub const ROM_WARN_FOLD: f64 = 0.08;

/// Flags from `rom::sweep`: joints whose skin loses or gains volume, or folds,
/// when the joint alone is bent, side-bent or twisted through its range.
pub fn rom_flags(rom: &Value) -> Vec<Value> {
    let mut flags: Vec<Value> = rom["joints"].as_array().into_iter().flatten().filter_map(|j| {
        let vol = j["worst"]["loss"].as_f64().unwrap_or(0.0);
        let fold = j["worstFold"]["share"].as_f64().unwrap_or(0.0);
        let warn = vol.abs() >= ROM_WARN_VOLUME || fold >= ROM_WARN_FOLD;
        if !warn && vol.abs() < ROM_INFO_VOLUME && fold < ROM_INFO_FOLD { return None; }
        let bone = j["bone"].as_str().unwrap_or("");
        // What the antisymmetric part says about the cause.
        let l = &j["loss"];
        let f = |k: &str| l[k].as_f64().unwrap_or(0.0);
        let one_sided = (f("bend+") - f("bend-")).abs().max((f("side+") - f("side-")).abs()) / 2.0 >= 0.5 * vol.abs();
        let pivot = j["pivotOffset"].as_f64().unwrap_or(0.0);
        let cause = if vol.abs() < ROM_INFO_VOLUME || !one_sided { None }
            else if pivot > 1.0 { Some("one side swells as the other collapses, and no pivot near the joint would keep the volume: the skin it bends is lopsided, the limb lying in or along the body. If the animal's limb stands free there, re-pose or reshape it. If its upper limb is enclosed in the body (a quadruped's upper arm or thigh), rig for that instead: rootReach out to where it comes free, a girdle to carry the root, and skin.paint to share the skin over it (describe --part chain, describe --skin); the default sweep can swing a root past the animal's range, so judge the strip at the angles the animal reaches") }
            else if pivot > 0.25 { Some("one side swells as the other collapses: the pivot sits off the centre of the skin it bends (pivotOffset); move the joint into that centre") }
            else { None };
        let mut what = vec![];
        if vol.abs() >= ROM_INFO_VOLUME { what.push(format!("{} {:.0}% of the volume it moves at {}", if vol > 0.0 { "loses" } else { "gains" }, vol.abs() * 100.0, j["worst"]["pose"].as_str().unwrap_or(""))); }
        if fold >= ROM_INFO_FOLD { what.push(format!("folds {:.0}% of its blended surface at {}", fold * 100.0, j["worstFold"]["pose"].as_str().unwrap_or(""))); }
        Some(json!({"severity": if warn { "warning" } else { "info" }, "source": "rom", "bone": bone, "parent": j["parent"],
            "volume": -vol, "folded": fold, "cause": cause, "look": format!("rom: {bone} {}{} (globberator rom RECIPE --joints {bone})", what.join("; "), cause.map(|c| format!(" — {c}")).unwrap_or_default())}))
    }).collect();
    // A range that runs a part into a neighbour: a warning when the animator
    // drives the joint that far (its own limits) and it goes deep.
    for j in rom["joints"].as_array().into_iter().flatten() {
        // Only bend+/- on a limited joint are authored endpoints. Side
        // and twist are fixed probes. A deeper probe must not mask a warning.
        let limited = |c: &Value| j["range"] == "limits" && matches!(c["pose"].as_str(), Some("bend+" | "bend-"));
        let depth = |c: &Value| c["depthOfHeight"].as_f64().unwrap_or(0.0);
        let warning = |c: &Value| limited(c) && depth(c) >= CLIP_WARN_DEPTH;
        let Some(c) = j["contacts"].as_array().into_iter().flatten()
            .filter(|c| c["kind"] == "collision")
            .max_by(|a, b| warning(a).cmp(&warning(b)).then_with(|| depth(a).total_cmp(&depth(b)))) else { continue };
        let bone = j["bone"].as_str().unwrap_or("");
        let into = c["into"].as_str().unwrap_or("");
        let pose = c["pose"].as_str().unwrap_or("");
        flags.push(json!({"severity": if warning(c) { "warning" } else { "info" }, "source": "rom", "kind": "collision", "bone": bone, "parent": j["parent"],
            "into": into, "pose": pose, "depthOfHeight": c["depthOfHeight"],
            "cause": if limited(c) { "the joint's own limits run it into a part it does not touch at rest: narrow the limits for the anatomy, or move or reshape the parts" }
                else { "a test pose reaches a separate part. Check whether any clip reaches this pose before changing the shape or motion" },
            "look": format!("rom: {bone} at {pose} passes into {into}, {:.1}% of the height deep (globberator rom RECIPE --joints {bone})", c["depthOfHeight"].as_f64().unwrap_or(0.0) * 100.0)}));
    }
    flags
}

/// Flags from `diag::clipping`: every collision or ground event (3+ vertices
/// in one frame, at least a clay voxel deep), with the clip and time to render.
pub fn clipping_flags(clipping: &Value) -> Vec<Value> {
    let mut flags = vec![];
    for (name, c) in clipping["clips"].as_object().into_iter().flatten() {
        for e in c["events"].as_array().into_iter().flatten() {
            let mut f = e.clone();
            let deep = e["depthOfHeight"].as_f64().unwrap_or(0.0) >= CLIP_WARN_DEPTH;
            f["severity"] = json!(if deep { "warning" } else { "info" });
            f["source"] = json!("clipping");
            f["clip"] = json!(name);
            let into = e["into"].as_str().map(|b| format!(" into {b}")).unwrap_or_else(|| " below the ground".into());
            f["look"] = json!(format!("{name} at {:.4}s: {}{into}", e["peakTime"].as_f64().unwrap_or(0.0), e["bone"].as_str().unwrap_or("")));
            flags.push(f);
        }
    }
    flags
}

/// Flags from `diag::rest_fusion`: appendages fused to the body or to each
/// other beyond their root in the rest pose.
pub fn rest_flags(fusion: &Value) -> Vec<Value> {
    fusion["fused"].as_array().into_iter().flatten().map(|f| {
        let mut f = f.clone();
        let far = f["reachOfHeight"].as_f64().unwrap_or(0.0) >= REST_WARN_REACH;
        f["severity"] = json!(if far { "warning" } else { "info" });
        f["source"] = json!("restFusion");
        f["look"] = json!(format!("rest pose: {} fused with {} near {}", f["bone"].as_str().unwrap_or(""), f["with"].as_str().unwrap_or(""), f["at"]));
        f["cause"] = json!("skin shared past the appendage's root: pose it clear if the animal's limb stands free there; if its upper limb lies inside the body that far, set rootReach on the limb out to where it comes free (describe --part chain)");
        f
    }).collect()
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

#[cfg(test)]
mod grading_tests {
    use super::*;

    #[test]
    fn only_actual_bend_limits_promote_a_rom_collision() {
        let mut rom = json!({"joints": [{"bone":"a", "range":"limits", "contacts":[
            {"kind":"collision", "pose":"side+", "depthOfHeight":0.12},
            {"kind":"collision", "pose":"twist-", "depthOfHeight":0.11},
            {"kind":"collision", "pose":"bend-", "depthOfHeight":0.04}
        ]}]});
        assert_eq!(rom_flags(&rom)[0]["severity"], "info");
        rom["joints"][0]["contacts"][2]["depthOfHeight"] = json!(0.06);
        let flags = rom_flags(&rom);
        assert_eq!(flags[0]["pose"], "bend-");
        assert_eq!(flags[0]["severity"], "warning");
        rom["joints"][0]["range"] = json!("chain");
        assert_eq!(rom_flags(&rom)[0]["severity"], "info");
    }
}
