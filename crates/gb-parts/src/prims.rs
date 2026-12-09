//! `prims`: a part built from primitives listed in the recipe, with an
//! optional bone chain. Use it for any feature the stock generators don't
//! cover (upright ears, horns, crests, whiskers, fins): no code needed.
//!
//! ```json
//! {"uid": "ear", "part": "prims", "on": "head", "params": {
//!   "offset": [0.06, 0.12, 0], "pitch": -10, "yaw": 10, "roll": -12,
//!   "blend": 0.03,
//!   "chain": [[0, 0, 0], [0, 0.06, 0], [0, 0.13, 0]],
//!   "shapes": [
//!     {"type": "loft", "rings": [[0, 0, 0, 0.05, 0.015], [0, 0.07, 0, 0.035, 0.01], [0, 0.13, 0, 0.004, 0.004]]},
//!     {"type": "cone", "a": [0, 0, 0], "b": [0, 0.1, 0], "r": [0.02, 0.004]},
//!     {"type": "ellipsoid", "center": [0, 0, 0], "radii": [0.02, 0.03, 0.01], "pitch": 0, "yaw": 0, "roll": 0}
//!   ],
//!   "dynamics": {"freq": 3.5, "damping": 0.35}
//! }}
//! ```
//! Coordinates are in the part frame (x outward on the left side, y up,
//! z forward), rotated by pitch/yaw/roll and mirrored for the right side.
//! With a chain, bones are `uid`, `uid_1`, ... and a leaf `uid_end`; shapes
//! without a `bone` index are weighted smoothly along the chain.
use crate::{BoneSpec, PartOut};
use gb_clay::{Prim, Ring};
use gb_core::{json, math::*};
use serde_json::Value;
use std::sync::Arc;

fn rot_xyz(p: f64, y: f64, r: f64) -> impl Fn(V3) -> V3 {
    // Same convention as the blob part: pitch about x, then yaw about y; roll about z first.
    let (cp, sp, cy, sy, cr, sr) = (p.cos(), p.sin(), y.cos(), y.sin(), r.cos(), r.sin());
    move |v: V3| {
        let v = [v[0] * cr - v[1] * sr, v[0] * sr + v[1] * cr, v[2]];
        let a = [v[0], v[1] * cp + v[2] * sp, -v[1] * sp + v[2] * cp];
        [a[0] * cy + a[2] * sy, a[1], -a[0] * sy + a[2] * cy]
    }
}

/// Bone names for a chain of `n` joints (the last is the leaf).
pub fn chain_bone_names(uid: &str, suffix: &str, n: usize) -> Vec<String> {
    (0..n).map(|k| if k == 0 { format!("{uid}{suffix}") } else if k + 1 == n { format!("{uid}_end{suffix}") } else { format!("{uid}_{k}{suffix}") }).collect()
}

fn seg_dist(p: V3, a: V3, b: V3) -> f64 {
    let ab = sub(b, a);
    let t = clamp(dot(sub(p, a), ab) / dot(ab, ab).max(1e-12), 0.0, 1.0);
    len(sub(p, add(a, scale(ab, t))))
}

const PARAM_KEYS: &[&str] = &["offset", "pitch", "yaw", "roll", "blend", "tone", "tag", "chain", "shapes", "dynamics", "contacts", "size", "cap", "_bones"];
const SHAPE_KEYS: &[&str] = &["type", "center", "radii", "pitch", "yaw", "roll", "a", "b", "r", "rings", "across", "blend", "tone", "subtract", "bone"];

/// Reject misspelt keys and malformed vectors instead of silently using defaults.
fn validate(uid: &str, params: &Value) -> Result<(), anyhow::Error> {
    let o = params.as_object().ok_or_else(|| anyhow::anyhow!("part {uid}: params must be an object"))?;
    for k in o.keys() {
        if !PARAM_KEYS.contains(&k.as_str()) { anyhow::bail!("part {uid}: unknown param \"{k}\" (valid: {})", PARAM_KEYS.join(", ")); }
    }
    let vec3 = |v: &Value, what: &str| -> Result<(), anyhow::Error> {
        if json::nums(v).len() != 3 || v.as_array().map_or(true, |a| a.len() != 3) { anyhow::bail!("part {uid}: {what} must be a 3-vector [x, y, z], got {v}"); }
        Ok(())
    };
    if let Some(v) = o.get("offset") { vec3(v, "offset")?; }
    if let Some(c) = o.get("contacts") {
        let c = c.as_object().ok_or_else(|| anyhow::anyhow!("part {uid}: contacts must be {{name: [x, y, z]}}"))?;
        for (k, v) in c { vec3(v, &format!("contacts.{k}"))?; }
    }
    for (si, sh) in o.get("shapes").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let so = sh.as_object().ok_or_else(|| anyhow::anyhow!("part {uid} shape {si}: must be an object"))?;
        for (k, v) in so {
            if !SHAPE_KEYS.contains(&k.as_str()) { anyhow::bail!("part {uid} shape {si}: unknown key \"{k}\" (valid: {})", SHAPE_KEYS.join(", ")); }
            if ["center", "radii", "a", "b", "across"].contains(&k.as_str()) { vec3(v, &format!("shape {si} {k}"))?; }
        }
    }
    Ok(())
}

/// Stock tip shapes for limbs, in units of the limb's end radius `u`
/// (part frame: y up, z forward; origin at the last joint). Each preset
/// declares heel/toe contacts on its sole so gaits and gates can plant it.
pub const TIP_PRESETS: &[&str] = &["cap", "hoof", "foot", "pad", "claw", "bird_foot"];
pub fn tip_preset(id: &str, u: f64) -> Option<Value> {
    let e = |c: [f64; 3], r: [f64; 3]| serde_json::json!({"type": "ellipsoid", "center": c.map(|x| x * u), "radii": r.map(|x| x * u)});
    let c = |a: [f64; 3], b: [f64; 3], r: [f64; 2]| serde_json::json!({"type": "cone", "a": a.map(|x| x * u), "b": b.map(|x| x * u), "r": r.map(|x| x * u)});
    let k = |h: [f64; 3], t: [f64; 3]| serde_json::json!({"heel": h.map(|x| x * u), "toe": t.map(|x| x * u)});
    let (shapes, contacts) = match id {
        "cap" => (vec![e([0.0, -0.2, 0.1], [1.05, 1.0, 1.15])], k([0.0, -1.2, -0.2], [0.0, -1.2, 0.4])),
        "hoof" => (vec![c([0.0, 0.2, 0.0], [0.0, -0.9, 0.25], [1.0, 1.25])], k([0.0, -2.0, -0.35], [0.0, -2.0, 0.85])),
        "foot" => (vec![e([0.0, -0.6, -0.3], [0.9, 0.6, 0.9]), e([0.0, -0.6, 1.2], [1.0, 0.6, 2.2])], k([0.0, -1.2, -0.3], [0.0, -1.2, 2.8])),
        "pad" => (vec![e([0.0, -0.4, 0.15], [1.15, 0.55, 1.2]), e([0.55, -0.6, 1.05], [0.3, 0.25, 0.25]), e([-0.55, -0.6, 1.05], [0.3, 0.25, 0.25]), e([0.0, -0.6, 1.25], [0.3, 0.25, 0.25])],
                  k([0.0, -0.88, -0.45], [0.0, -0.84, 1.2])),
        "claw" => (vec![c([0.0, 0.0, 0.0], [0.0, -1.4, 0.9], [0.75, 0.12])], k([0.0, -1.45, 0.75], [0.0, -1.5, 1.0])),
        "bird_foot" => (vec![c([0.0, 0.0, 0.0], [-1.3, -0.8, 3.0], [0.5, 0.2]), c([0.0, 0.0, 0.0], [0.0, -0.8, 3.4], [0.5, 0.2]),
                             c([0.0, 0.0, 0.0], [1.3, -0.8, 3.0], [0.5, 0.2]), c([0.0, 0.0, 0.0], [0.0, -0.8, -1.6], [0.45, 0.2])],
                        k([0.0, -1.0, -1.5], [0.0, -1.0, 3.4])),
        _ => return None,
    };
    Some(serde_json::json!({"shapes": shapes, "contacts": contacts}))
}

pub fn prims(uid: &str, side: f64, suffix: &str, origin: V3, host_bone: &str, params: &Value) -> Result<PartOut, anyhow::Error> {
    validate(uid, params)?;
    let o = json::v3k(params, "offset").unwrap_or([0.0; 3]);
    let rot = rot_xyz(json::f_or(params, "pitch", 0.0) * D2R, json::f_or(params, "yaw", 0.0) * D2R, json::f_or(params, "roll", 0.0) * D2R);
    // Left-side world point, then mirror x for the right side.
    let world = |p: V3| { let w = add(o, rot(p)); add(origin, [w[0] * side, w[1], w[2]]) };
    let wdir = |d: V3| { let w = rot(d); norm([w[0] * side, w[1], w[2]]) };
    let blend = json::f(params, "blend", 0.03);
    let tone = json::fo(params, "tone");
    let tag = json::s(params, "tag").map(str::to_string).unwrap_or_else(|| uid.to_string());

    let chain: Vec<V3> = json::rows(params.get("chain").unwrap_or(&Value::Null)).iter().map(|r| world([r[0], r[1], r[2]])).collect();
    if chain.len() == 1 { anyhow::bail!("part {uid}: a chain needs at least two joints (the last is the leaf)"); }
    // `_bones` (internal): weight along an existing chain (a limb's own bones) and add none.
    let given: Option<Vec<String>> = params.get("_bones").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect());
    let names = given.clone().unwrap_or_else(|| chain_bone_names(uid, suffix, chain.len()));
    let mut out = PartOut::default();
    for (k, p) in chain.iter().enumerate().filter(|_| given.is_none()) {
        let parent = if k == 0 { host_bone.to_string() } else { names[k - 1].clone() };
        let mut b = BoneSpec::new(&names[k], Some(&parent), *p);
        b.leaf = k + 1 == chain.len();
        out.bones.push(b);
    }
    // Smooth weights along the chain: each segment belongs to its start bone.
    let segs: Vec<(V3, V3, String, f64)> = chain.windows(2).enumerate().map(|(k, w)| (w[0], w[1], names[k].clone(), len(sub(w[1], w[0])))).collect();
    let chain_weights: Option<gb_clay::BoneWeights> = if segs.is_empty() { None } else {
        let segs = segs.clone();
        Some(Arc::new(move |p: V3| {
            let ds: Vec<f64> = segs.iter().map(|(a, b, _, _)| seg_dist(p, *a, *b)).collect();
            let dmin = ds.iter().cloned().fold(f64::INFINITY, f64::min);
            let mut w: Vec<(String, f64)> = segs.iter().zip(&ds).map(|((_, _, n, l), d)| (n.clone(), (-(d - dmin) / (0.25 * l).max(1e-4)).exp())).filter(|(_, w)| *w > 1e-3).collect();
            let t: f64 = w.iter().map(|x| x.1).sum();
            for x in &mut w { x.1 /= t; }
            w
        }))
    };

    let shapes = params.get("shapes").and_then(Value::as_array).cloned().unwrap_or_default();
    if shapes.is_empty() { anyhow::bail!("part {uid}: params.shapes is empty"); }
    for (si, s) in shapes.iter().enumerate() {
        let v3 = |k: &str| json::v3k(s, k).ok_or_else(|| anyhow::anyhow!("part {uid} shape {si}: needs {k}"));
        let mut prim = match json::s(s, "type").unwrap_or("") {
            "ellipsoid" => {
                let r2 = rot_xyz(json::f_or(s, "pitch", 0.0) * D2R, json::f_or(s, "yaw", 0.0) * D2R, json::f_or(s, "roll", 0.0) * D2R);
                let axes = [wdir(r2([1.0, 0.0, 0.0])), wdir(r2([0.0, 1.0, 0.0])), wdir(r2([0.0, 0.0, 1.0]))];
                Prim::ellipsoid(world(v3("center")?), axes, v3("radii")?)
            }
            "cone" => {
                let r = json::nums(s.get("r").unwrap_or(&Value::Null));
                if r.len() != 2 { anyhow::bail!("part {uid} shape {si}: cone needs r: [r1, r2]"); }
                Prim::round_cone(world(v3("a")?), world(v3("b")?), r[0], r[1])
            }
            "loft" => {
                // rings: [x, y, z, width, thickness]; width along `across` (default x).
                let rows = json::rows(s.get("rings").unwrap_or(&Value::Null));
                if rows.len() < 2 { anyhow::bail!("part {uid} shape {si}: loft needs two or more rings"); }
                let across = json::v3k(s, "across").unwrap_or([1.0, 0.0, 0.0]);
                let cs: Vec<V3> = rows.iter().map(|r| world([r[0], r[1], r[2]])).collect();
                let rings = (0..rows.len()).map(|i| {
                    let n = norm(sub(cs[(i + 1).min(cs.len() - 1)], cs[i.saturating_sub(1)]));
                    let a0 = wdir(across);
                    let a = norm(sub(a0, scale(n, dot(a0, n))));
                    Ring { c: cs[i], n, a, ra: rows[i][3].max(1e-4), b: cross(n, a), rb: rows[i][4].max(1e-4) }
                }).collect();
                Prim::loft(rings)
            }
            other => anyhow::bail!("part {uid} shape {si}: unknown type \"{other}\" (ellipsoid, cone, loft)"),
        };
        prim = prim.blend(json::f(s, "blend", blend)).tone(json::fo(s, "tone").or(tone)).tag(&tag);
        prim.subtract = json::b(s, "subtract") == Some(true);
        prim = match (s.get("bone").and_then(Value::as_u64), &chain_weights) {
            (Some(k), _) if (k as usize) < names.len() => prim.bone(&names[k as usize]),
            (Some(k), _) => anyhow::bail!("part {uid} shape {si}: bone {k} is outside the chain"),
            (None, Some(w)) => prim.weights(w.clone()),
            (None, None) => prim.bone(host_bone),
        };
        out.primitives.push(prim);
    }
    if let Some(c) = params.get("contacts").and_then(Value::as_object) {
        for (k, v) in c { if let Some(p) = json::v3(v) { out.contacts.push((k.clone(), world(p))); } }
    }
    Ok(out)
}
