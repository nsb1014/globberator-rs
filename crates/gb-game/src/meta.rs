//! Engine metadata: metres from a measured landmark, root motion, sockets,
//! collision shapes and bone naming checks.
use anyhow::{anyhow, bail, Result};
use gb_core::{json as j, math::*, Recipe};
use gb_motion::{Channel, Clip, Track};
use gb_rig::{Asset, Bone};
use serde_json::{json, Value};

fn dominant(asset: &Asset, v: usize) -> usize {
    let (mut b, mut w) = (asset.skin_index[4 * v] as usize, asset.skin_weight[4 * v]);
    for k in 1..4 { if asset.skin_weight[4 * v + k] > w { w = asset.skin_weight[4 * v + k]; b = asset.skin_index[4 * v + k] as usize; } }
    b
}

fn spine_names(recipe: &Recipe) -> Vec<String> {
    j::arr(recipe.get("rig"), "spine").iter().map(|b| j::s(b, "name").unwrap_or("").to_string()).collect()
}

/// Landmark height in creature units: withers | height | length.
pub fn measure(asset: &Asset, what: &str, recipe: &Recipe) -> Result<f64> {
    let (lo, hi) = asset.bounds();
    match what {
        "height" => Ok(hi[1]),
        "length" => Ok(hi[2] - lo[2]),
        "withers" => {
            let spine = spine_names(recipe);
            let fore = recipe.limbs().iter().find(|l| j::s(l, "role") == Some("foreleg"));
            let parent = fore.and_then(|f| asset.layout.limbs.iter().find(|(_, e)| Some(e.uid.as_str()) == j::s(f, "uid"))).map(|(_, e)| e.parent_bone.clone());
            let last = parent.and_then(|p| spine.iter().position(|n| *n == p)).ok_or_else(|| anyhow!("scale.measure withers needs a foreleg mounted on the spine; use \"height\" or \"length\" for other body plans"))?;
            let trunk: Vec<usize> = spine[..=last].iter().filter_map(|n| asset.bone_index.get(n).copied()).collect();
            let mut top = f64::NEG_INFINITY;
            for v in 0..asset.vertex_count() {
                if trunk.contains(&dominant(asset, v)) { top = top.max(asset.positions[3 * v + 1] as f64); }
            }
            Ok(top)
        }
        other => bail!("unknown measure {other}"),
    }
}

pub struct Scale { pub meters_per_unit: f64, pub source: String }

pub fn resolve_scale(asset: &Asset, recipe: &Recipe, over: Option<&Value>) -> Result<Scale> {
    let sc = over.cloned().unwrap_or_else(|| recipe.get("scale").clone());
    if sc.is_null() { return Ok(Scale { meters_per_unit: 1.0, source: "unscaled (1 unit = 1 m)".into() }); }
    if let Some(m) = j::fo(&sc, "metersPerUnit").filter(|m| *m != 0.0) { return Ok(Scale { meters_per_unit: m, source: "metersPerUnit".into() }); }
    let what = j::s(&sc, "measure").unwrap_or("withers");
    let units = measure(asset, what, recipe)?;
    let m = j::f(&sc, "meters", 1.0);
    Ok(Scale { meters_per_unit: m / units, source: format!("{what} = {} m", fmt_num(m)) })
}

pub fn fmt_num(x: f64) -> String { let v = json!(x); if x.fract() == 0.0 { format!("{}", x as i64) } else { v.to_string() } }

/// Scale geometry, rest data and position tracks by s (rotations unchanged).
pub fn scale_asset(asset: &mut Asset, clips: &mut [Clip], s: f64) {
    if s == 1.0 { return; }
    for p in &mut asset.positions { *p = (*p as f64 * s) as f32; }
    for b in &mut asset.bones { b.rest = scale(b.rest, s); }
    for (_, c) in &mut asset.contacts { *c = scale(*c, s); }
    for clip in clips {
        for t in &mut clip.tracks {
            if let Channel::Translation(v) = &mut t.channel { for p in v { for c in p.iter_mut() { *c = (*c as f64 * s) as f32; } } }
        }
    }
    asset.ground *= s;
}

/// Root-motion variant: the root joint travels +Z at `speed`.
pub fn with_root_motion(clip: &Clip, speed: f64) -> Clip {
    let mut out = clip.clone();
    out.tracks.retain(|t| t.bone != 0 || !matches!(t.channel, Channel::Translation(_)));
    let n = clip.times.len();
    let end = clip.times[n - 1] as f64;
    let vals: Vec<[f32; 3]> = clip.times.iter().map(|&t| [0.0, 0.0, (speed * t as f64 * clip.duration / end.max(1e-12)) as f32]).collect();
    out.tracks.push(Track { bone: 0, channel: Channel::Translation(vals) });
    out
}

/// Zero-weight socket bones appended to the skeleton (head, mouth, paws, tail tip, recipe.sockets).
pub fn add_sockets(asset: &mut Asset, recipe: &Recipe, s: f64, ground_units: f64) -> Result<Vec<Value>> {
    let spine = spine_names(recipe);
    let head = spine.last().cloned();
    let mut wanted: Vec<(String, String, V3)> = vec![];
    let put = |w: &mut Vec<(String, String, V3)>, name: String, bone: String, at: V3| {
        if let Some(e) = w.iter_mut().find(|e| e.0 == name) { *e = (name, bone, at) } else { w.push((name, bone, at)) }
    };
    let rest_of = |a: &Asset, n: &str| a.bone(n).map(|b| b.rest);
    if let Some(h) = &head { if let Some(r) = rest_of(asset, h) { put(&mut wanted, "socket_head".into(), h.clone(), r); } }
    if let (Some(nose), Some(h)) = (asset.layout.primitives.iter().find(|p| p.tag == "nose"), &head) {
        if let gb_clay::Shape::Ellipsoid { center: c, radii: r, .. } = &nose.shape {
            put(&mut wanted, "socket_mouth".into(), h.clone(), [c[0] * s, (c[1] + ground_units - r[1] * 2.2) * s, (c[2] - r[2] * 0.8) * s]);
        }
    }
    for (key, limb) in &asset.layout.limbs {
        let last = limb.bones.last().unwrap().clone();
        let role = limb.role.as_str();
        let compat = j::s(&recipe.0, "compat") == Some("globberator-3js");
        let is_leg = if compat { role == "foreleg" || role == "hindleg" } else { role.to_ascii_lowercase().contains("leg") };
        if is_leg {
            let heel = asset.contacts.iter().find(|(k, _)| *k == format!("{key}.heel")).map(|c| c.1);
            let toe = asset.contacts.iter().find(|(k, _)| *k == format!("{key}.toe")).map(|c| c.1);
            let at = match (heel, toe) { (Some(h), Some(t)) => lerp3(h, t, 0.5), _ => rest_of(asset, &last).unwrap() };
            // The JS engine put the sole on the ground; the animator plants the
            // sole where the foot actually is (feet need not be the lowest point at rest).
            let sole_y = if compat { 0.0 } else { match (heel, toe) { (Some(h), Some(t)) => h[1].min(t[1]), _ => at[1] } };
            put(&mut wanted, format!("socket_{key}"), last.clone(), [at[0], sole_y, at[2]]);
            // Heel and toe markers: a rolling foot stays planted on one of them.
            if !compat {
                if let (Some(h), Some(t)) = (heel, toe) {
                    put(&mut wanted, format!("contact_{key}_heel"), last.clone(), h);
                    put(&mut wanted, format!("contact_{key}_toe"), last.clone(), t);
                }
            }
        } else if role == "tail" {
            let r = rest_of(asset, &last).unwrap();
            put(&mut wanted, "socket_tail_tip".into(), last, r);
        }
    }
    for sk in j::arr(&recipe.0, "sockets") {
        let name = j::s(sk, "name").unwrap_or("socket");
        let name = if name.starts_with("socket_") { name.to_string() } else { format!("socket_{name}") };
        let at = j::v3k(sk, "at").unwrap_or([0.0; 3]);
        put(&mut wanted, name, j::s(sk, "bone").unwrap_or("").to_string(), [at[0] * s, (at[1] + ground_units) * s, at[2] * s]);
    }
    let mut out = vec![];
    for (name, bone, at) in wanted {
        let parent = *asset.bone_index.get(&bone).ok_or_else(|| anyhow!("socket {name}: no bone {bone}"))?;
        asset.bone_index.insert(name.clone(), asset.bones.len());
        asset.bones.push(Bone { name: name.clone(), parent: Some(parent), rest: at, leaf: true });
        out.push(json!({"name": name, "bone": bone, "position": at.map(|v| round_dp(v, 5))}));
    }
    Ok(out)
}

pub fn collision_shapes(asset: &Asset, recipe: &Recipe) -> Value {
    let trunk: Vec<usize> = spine_names(recipe).iter().filter_map(|n| asset.bone_index.get(n).copied()).collect();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in 0..asset.vertex_count() {
        if !trunk.contains(&dominant(asset, v)) { continue; }
        for k in 0..3 { let p = asset.positions[3 * v + k] as f64; lo[k] = lo[k].min(p); hi[k] = hi[k].max(p); }
    }
    let r = |v: f64| round_dp(v, 4);
    let r3 = |a: V3| a.map(r);
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let radius = (hi[0] - lo[0]).max(hi[1] - lo[1]) / 2.0;
    let length = hi[2] - lo[2];
    let (bmin, bmax) = asset.bounds();
    let size = sub(bmax, bmin);
    let cr = size[0].min(size[2]) / 2.0;
    json!({
        "body": {"type": "capsule", "axis": "z", "center": r3(center), "radius": r(radius), "height": r(length.max(2.0 * radius)), "halfSegment": r((length / 2.0 - radius).max(0.0))},
        "controller": {"type": "capsule", "axis": "y", "center": r3([0.0, size[1].max(2.0 * cr) / 2.0, (bmin[2] + bmax[2]) / 2.0]), "radius": r(cr), "height": r(size[1].max(2.0 * cr))},
        "bounds": {"min": r3(bmin), "max": r3(bmax)},
    })
}

/// Lower snake case, sides as _L/_R suffixes, every side bone mirrored.
pub fn check_bone_names(names: &[String]) -> Vec<String> {
    let mut issues = vec![];
    for n in names {
        let base = n.strip_suffix("_L").or_else(|| n.strip_suffix("_R")).unwrap_or(n);
        let ok = base.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && base.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok { issues.push(format!("{n}: not lower snake case")); }
        for (suf, twin) in [("_L", "_R"), ("_R", "_L")] {
            if let Some(b) = n.strip_suffix(suf) {
                let t = format!("{b}{twin}");
                if !names.contains(&t) { issues.push(format!("{n}: no mirrored {t}")); }
            }
        }
        if n.contains("_L_") || n.contains("_R_") { issues.push(format!("{n}: side marker must be the suffix")); }
    }
    issues
}
