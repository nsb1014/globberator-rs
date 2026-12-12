//! Weight painting as data: `skin.paint` in a recipe is a list of brush
//! operations applied in order to the automatic skin weights. Each acts in a
//! region measured in a bone's own frame (a span along it, a distance from it,
//! a side), so a stroke stays on the same anatomy when the model is reshaped
//! or re-posed, and a stroke on an unsuffixed bone (`fore_upper`) paints both
//! sides, mirrored.
//!
//! Operations (`op`):
//! - `set`: blend `bone`'s weight toward `value` (0..1).
//! - `add`: add `value` to `bone`'s weight (negative removes).
//! - `scale`: multiply `bone`'s weight by `value`.
//! - `transfer`: move `bone`'s weight to `to` (all of it, or `value` of it).
//! - `limit`: `bone` keeps weight only inside the region.
//! - `exclude`: remove `bone`, redistributing to existing weights or to the
//!   required fallback `to` where this is the only influence.
//! - `smooth`: average every weight with its neighbours on the surface,
//!   `iterations` times (default 4) at `strength` (default 0.5).
//! Each takes `region` (default: everywhere) and the other weights are scaled
//! so every vertex still sums to 1. Region keys:
//! - `bone`: the bone whose frame measures the region (default: the op's bone).
//! - `dominant`: restrict the stroke to skin currently led by this bone.
//! - `along`: [from, to] along the bone, 0 at its head and 1 at its tail
//!   (default [-inf, inf]).
//! - `within`: distance from the bone's segment, in bone lengths (default inf).
//! - `side`: `in` (toward the midline), `out`, `front`, `back`, `up`, `down`:
//!   the half around the bone facing that way.
//! - `edge`: soft edge width, in bone lengths (default 0.1).
use crate::MAX_INFLUENCES;
use gb_core::math::*;
use gb_parts::BoneSpec;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;

const OPS: [&str; 7] = ["exclude", "set", "add", "scale", "transfer", "limit", "smooth"];
const OP_KEYS: [&str; 7] = ["op", "bone", "to", "value", "region", "iterations", "strength"];
const REGION_KEYS: [&str; 6] = ["dominant", "bone", "along", "within", "side", "edge"];
const SIDES: [&str; 6] = ["in", "out", "front", "back", "up", "down"];

struct Frame { head: V3, axis: V3, length: f64 }

/// Each bone's frame: from its head to its first child's head (a child that
/// continues its own name first), or, for a leaf, half its parent's length on.
fn frames(bones: &[BoneSpec]) -> HashMap<String, Frame> {
    let index: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();
    let stem = |n: &str| n.rsplit_once('_').map_or(n.to_string(), |(a, _)| a.to_string());
    bones.iter().enumerate().map(|(i, b)| {
        let kids: Vec<usize> = (0..bones.len()).filter(|&c| bones[c].parent.as_deref() == Some(b.name.as_str())).collect();
        let base = stem(&b.name.trim_end_matches("_L").trim_end_matches("_R").to_string());
        let child = kids.iter().copied().find(|&c| bones[c].name.starts_with(&base)).or(kids.first().copied());
        let tail = match child {
            Some(c) => bones[c].position,
            None => match b.parent.as_deref().and_then(|p| index.get(p)) {
                Some(&p) => add(b.position, scale(sub(b.position, bones[p].position), 0.5)),
                None => add(b.position, [0.0, 0.0, 0.01]),
            },
        };
        let _ = i;
        let d = sub(tail, b.position);
        let length = len(d).max(1e-6);
        (b.name.clone(), Frame { head: b.position, axis: scale(d, 1.0 / length), length })
    }).collect()
}

fn smoothstep(e: f64, x: f64) -> f64 {
    // 1 inside (x <= 0), 0 beyond the edge (x >= e).
    if x <= 0.0 { 1.0 } else if x >= e { 0.0 } else { let s = 1.0 - x / e; s * s * (3.0 - 2.0 * s) }
}

/// The region's mask at `p` for a stroke on side `sign` (+1 left, -1 right, 0 centre).
fn mask(region: &Value, fr: &Frame, p: V3, sign: f64) -> f64 {
    let edge = region.get("edge").and_then(Value::as_f64).unwrap_or(0.1) * fr.length;
    let d = sub(p, fr.head);
    let t = dot(d, fr.axis) / fr.length;
    let mut m = 1.0;
    if let Some(a) = region.get("along").and_then(Value::as_array) {
        let lo = a.first().and_then(Value::as_f64).unwrap_or(f64::NEG_INFINITY);
        let hi = a.get(1).and_then(Value::as_f64).unwrap_or(f64::INFINITY);
        m *= smoothstep(edge, (lo - t) * fr.length).min(smoothstep(edge, (t - hi) * fr.length));
    }
    let tc = t.clamp(0.0, 1.0);
    let perp = sub(d, scale(fr.axis, tc * fr.length));
    if let Some(w) = region.get("within").and_then(Value::as_f64) {
        m *= smoothstep(edge, len(perp) - w * fr.length);
    }
    if let Some(side) = region.get("side").and_then(Value::as_str) {
        let out = if sign != 0.0 { sign } else if fr.head[0] >= 0.0 { 1.0 } else { -1.0 };
        let dir = match side { "in" => [-out, 0.0, 0.0], "out" => [out, 0.0, 0.0], "front" => [0.0, 0.0, 1.0], "back" => [0.0, 0.0, -1.0], "up" => [0.0, 1.0, 0.0], _ => [0.0, -1.0, 0.0] };
        // The half facing `dir` across the bone, with the edge as its fade.
        let across = sub(dir, scale(fr.axis, dot(dir, fr.axis)));
        if len(across) > 1e-9 { m *= smoothstep(edge, -dot(perp, norm(across))); }
    }
    m
}

fn check(op: &Value, i: usize) -> Result<()> {
    let o = op.as_object().ok_or_else(|| anyhow!("skin.paint[{i}] must be an object"))?;
    for k in o.keys() { if !OP_KEYS.contains(&k.as_str()) { bail!("skin.paint[{i}]: unknown key {k} (keys: {OP_KEYS:?})"); } }
    let name = op.get("op").and_then(Value::as_str).ok_or_else(|| anyhow!("skin.paint[{i}]: op is required ({OPS:?})"))?;
    if !OPS.contains(&name) { bail!("skin.paint[{i}]: unknown op {name} ({OPS:?})"); }
    if name != "smooth" && op.get("bone").and_then(Value::as_str).is_none() { bail!("skin.paint[{i}]: {name} needs a bone"); }
    if matches!(name, "transfer" | "exclude") && op.get("to").and_then(Value::as_str).is_none() { bail!("skin.paint[{i}]: {name} needs to"); }
    if name == "smooth" {
        if op.get("iterations").is_some_and(|x| x.as_u64().is_none()) { bail!("skin.paint[{i}].iterations must be a nonnegative integer"); }
        if op.get("strength").is_some_and(|x| !x.as_f64().is_some_and(|f| (0.0..=1.0).contains(&f))) { bail!("skin.paint[{i}].strength must be in 0..1"); }
    }
    if matches!(name, "set" | "add" | "scale") && op.get("value").and_then(Value::as_f64).is_none() { bail!("skin.paint[{i}]: {name} needs a numeric value"); }
    if let Some(r) = op.get("region") {
        let r = r.as_object().ok_or_else(|| anyhow!("skin.paint[{i}].region must be an object"))?;
        for k in r.keys() { if !REGION_KEYS.contains(&k.as_str()) { bail!("skin.paint[{i}].region: unknown key {k} (keys: {REGION_KEYS:?})"); } }
        if let Some(s) = r.get("side") { if !s.as_str().is_some_and(|s| SIDES.contains(&s)) { bail!("skin.paint[{i}].region.side must be one of {SIDES:?}"); } }
        if let Some(a) = r.get("along") { if a.as_array().map_or(true, |a| a.len() != 2 || a.iter().any(|x| !x.is_number())) { bail!("skin.paint[{i}].region.along must be [from, to]"); } }
        for k in ["within", "edge"] { if r.get(k).is_some_and(|x| !x.is_number()) { bail!("skin.paint[{i}].region.{k} must be a number"); } }
        for k in ["bone", "dominant"] { if r.get(k).is_some_and(|x| !x.is_string()) { bail!("skin.paint[{i}].region.{k} must be a bone name"); } }
        if name == "smooth" && op.get("bone").is_none() && r.get("bone").is_none() && r.keys().any(|k| k != "dominant") {
            bail!("skin.paint[{i}]: smoothing a spatial region needs region.bone");
        }
    }
    Ok(())
}

/// The strokes an op expands to: one per side for an unsuffixed bone that
/// exists as `_L` and `_R`, each with every bone name resolved for its side.
fn sides(op: &Value, index: &HashMap<String, usize>, i: usize) -> Result<Vec<(f64, HashMap<String, String>)>> {
    let names: Vec<String> = [op.get("bone"), op.get("to"), op.get("region").and_then(|r| r.get("bone")), op.get("region").and_then(|r| r.get("dominant"))]
        .into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    let paired = names.iter().any(|n| !index.contains_key(n) && index.contains_key(&format!("{n}_L")) && index.contains_key(&format!("{n}_R")));
    let mut out = vec![];
    for (sign, suffix) in if paired { vec![(1.0, "_L"), (-1.0, "_R")] } else { vec![(0.0, "")] } {
        let mut map = HashMap::new();
        for n in &names {
            let r = if index.contains_key(n) { n.clone() } else { format!("{n}{suffix}") };
            if !index.contains_key(&r) { bail!("skin.paint[{i}]: no bone {n}"); }
            map.insert(n.clone(), r);
        }
        out.push((sign, map));
    }
    Ok(out)
}

fn normalise(w: &mut Vec<(usize, f64)>) {
    w.retain(|e| e.1 > 1e-6);
    let s: f64 = w.iter().map(|e| e.1).sum();
    if s > 0.0 { for e in w.iter_mut() { e.1 /= s; } }
}

/// Set `bone` to `target` at a vertex, scaling the others to make room.
fn set_weight(w: &mut Vec<(usize, f64)>, bone: usize, target: f64) {
    let target = target.clamp(0.0, 1.0);
    let others: f64 = w.iter().filter(|e| e.0 != bone).map(|e| e.1).sum();
    if others <= 1e-9 && target < 1.0 { return; }
    let k = if others > 1e-9 { (1.0 - target) / others } else { 0.0 };
    for e in w.iter_mut() { if e.0 != bone { e.1 *= k; } }
    match w.iter_mut().find(|e| e.0 == bone) { Some(e) => e.1 = target, None => w.push((bone, target)) }
    normalise(w);
}

/// Apply `skin.paint` to the weights in place. Returns a report per stroke.
pub fn paint(recipe_skin: &Value, bones: &[BoneSpec], bone_index: &HashMap<String, usize>, positions: &[f32], indices: &[u32],
             skin_index: &mut [u16], skin_weight: &mut [f32]) -> Result<Value> {
    let Some(ops) = recipe_skin.get("paint") else { return Ok(json!([])) };
    let ops = ops.as_array().ok_or_else(|| anyhow!("skin.paint must be a list of strokes"))?;
    for (i, op) in ops.iter().enumerate() { check(op, i)?; }
    let fr = frames(bones);
    let n = positions.len() / 3;
    let mut w: Vec<Vec<(usize, f64)>> = (0..n).map(|v| (0..4).filter(|&k| skin_weight[4 * v + k] > 0.0)
        .map(|k| (skin_index[4 * v + k] as usize, skin_weight[4 * v + k] as f64)).collect()).collect();
    let mut nbr: Vec<Vec<usize>> = vec![vec![]; n];
    for t in indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (a, b) = (a as usize, b as usize);
            if !nbr[a].contains(&b) { nbr[a].push(b); }
            if !nbr[b].contains(&a) { nbr[b].push(a); }
        }
    }
    let pos = |v: usize| [positions[3 * v] as f64, positions[3 * v + 1] as f64, positions[3 * v + 2] as f64];
    let mut report = vec![];
    for (i, op) in ops.iter().enumerate() {
        let name = op["op"].as_str().unwrap();
        let empty = json!({});
        let region = op.get("region").unwrap_or(&empty);
        let value = op.get("value").and_then(Value::as_f64);
        let mut touched = 0usize;
        for (sign, map) in sides(op, bone_index, i)? {
            let bone = op.get("bone").and_then(Value::as_str).map(|b| map[b].clone());
            let frame_bone = region.get("bone").and_then(Value::as_str).map(|b| map[b].clone()).or(bone.clone());
            let frame = frame_bone.as_ref().map(|b| &fr[b]);
            let owner = region.get("dominant").and_then(Value::as_str).map(|b| bone_index[&map[b]]);
            // Freeze membership at the start of each stroke, even over multiple
            // smoothing passes. A limit acts on the complement of its mask.
            let m: Vec<f64> = (0..n).map(|v| {
                if let Some(owner) = owner {
                    let dominant = w[v].iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
                    if dominant.map(|e| e.0) != Some(owner) { return if name == "limit" { 1.0 } else { 0.0 }; }
                }
                match (frame, region.as_object().is_some_and(|r| !r.is_empty())) {
                    (Some(f), true) => mask(region, f, pos(v), sign),
                    _ => 1.0,
                }
            }).collect();
            touched += m.iter().filter(|&&x| if name == "limit" { x < 0.999 } else { x > 1e-3 }).count();
            let b = bone.as_ref().map(|b| bone_index[b]);
            match name {
                "set" => for v in 0..n { if m[v] > 0.0 { let cur = w[v].iter().find(|e| Some(e.0) == b).map_or(0.0, |e| e.1); set_weight(&mut w[v], b.unwrap(), cur + (value.unwrap() - cur) * m[v]); } },
                "add" => for v in 0..n { if m[v] > 0.0 { let cur = w[v].iter().find(|e| Some(e.0) == b).map_or(0.0, |e| e.1); set_weight(&mut w[v], b.unwrap(), cur + value.unwrap() * m[v]); } },
                "scale" => for v in 0..n { if m[v] > 0.0 { let cur = w[v].iter().find(|e| Some(e.0) == b).map_or(0.0, |e| e.1); set_weight(&mut w[v], b.unwrap(), cur * (1.0 + (value.unwrap() - 1.0) * m[v])); } },
                "limit" => for v in 0..n { if m[v] < 1.0 { let cur = w[v].iter().find(|e| Some(e.0) == b).map_or(0.0, |e| e.1); if cur > 0.0 { set_weight(&mut w[v], b.unwrap(), cur * m[v]); } } },
                "exclude" => {
                    let from = b.unwrap();
                    let to = bone_index[&map[op["to"].as_str().unwrap()]];
                    if from == to { bail!("skin.paint[{i}]: exclude needs a distinct fallback bone"); }
                    for v in 0..n {
                        if m[v] <= 0.0 { continue; }
                        let Some((_, current)) = w[v].iter().find(|e| e.0 == from).copied() else { continue };
                        if w[v].len() == 1 {
                            w[v].push((to, m[v]));
                        }
                        set_weight(&mut w[v], from, current * (1.0 - m[v]));
                    }
                }
                "transfer" => {
                    let to = bone_index[&map[op["to"].as_str().unwrap()]];
                    let share = value.unwrap_or(1.0).clamp(0.0, 1.0);
                    for v in 0..n {
                        if m[v] <= 0.0 { continue; }
                        let Some(k) = w[v].iter().position(|e| Some(e.0) == b) else { continue };
                        let amount = w[v][k].1 * share * m[v];
                        w[v][k].1 -= amount;
                        match w[v].iter_mut().find(|e| e.0 == to) { Some(e) => e.1 += amount, None => w[v].push((to, amount)) }
                        normalise(&mut w[v]);
                    }
                }
                _ => {
                    let iters = op.get("iterations").and_then(Value::as_u64).unwrap_or(4) as usize;
                    let strength = op.get("strength").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0);
                    for _ in 0..iters {
                        let next: Vec<Vec<(usize, f64)>> = (0..n).map(|v| {
                            let a = strength * m[v];
                            if a <= 0.0 || nbr[v].is_empty() { return w[v].clone(); }
                            let mut acc: Vec<(usize, f64)> = w[v].iter().map(|e| (e.0, e.1 * (1.0 - a))).collect();
                            let k = a / nbr[v].len() as f64;
                            for &u in &nbr[v] { for e in &w[u] { match acc.iter_mut().find(|x| x.0 == e.0) { Some(x) => x.1 += e.1 * k, None => acc.push((e.0, e.1 * k)) } } }
                            normalise(&mut acc);
                            acc
                        }).collect();
                        w = next;
                    }
                }
            }
        }
        report.push(json!({"op": name, "bone": op.get("bone"), "vertices": touched}));
    }
    for v in 0..n {
        let mut e = w[v].clone();
        e.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        e.truncate(MAX_INFLUENCES);
        let s: f64 = e.iter().map(|x| x.1).sum();
        for k in 0..4 {
            let (b, x) = e.get(k).copied().unwrap_or((0, 0.0));
            skin_index[4 * v + k] = b as u16;
            skin_weight[4 * v + k] = if s > 0.0 { (x / s) as f32 } else { 0.0 };
        }
    }
    Ok(json!(report))
}
