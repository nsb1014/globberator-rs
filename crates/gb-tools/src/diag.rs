//! Threshold-free diagnostics: interpenetration, stretch and pinch on the
//! deformed mesh, LOD silhouette difference, and proportion ratios. They help
//! locate a problem already seen in a render; none of them passes or fails.
use gb_core::math::*;
use gb_game::{bvh::Bvh, lod::Lod};
use gb_motion::{pose_at, skin_vertices, Clip};
use gb_rig::Asset;
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

fn r(v: f64) -> f64 { round_dp(v, 4) }

/// Bone with the largest weight on each vertex.
fn dominant_bone(asset: &Asset) -> Vec<usize> {
    (0..asset.vertex_count()).map(|v| {
        let mut best = (0usize, -1f32);
        for k in 0..4 { let w = asset.skin_weight[4 * v + k]; if w > best.1 { best = (asset.skin_index[4 * v + k] as usize, w); } }
        best.0
    }).collect()
}

fn edges(indices: &[u32]) -> Vec<(u32, u32)> {
    let mut e: Vec<(u32, u32)> = indices.chunks_exact(3).flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
    e.sort_unstable();
    e.dedup();
    e
}

fn dist(p: &[f32], a: u32, b: u32) -> f64 {
    let (a, b) = (3 * a as usize, 3 * b as usize);
    let d = [p[a] - p[b], p[a + 1] - p[b + 1], p[a + 2] - p[b + 2]];
    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f64).sqrt()
}

/// Vertices inside the surface: a ray along the vertex normal whose nearest
/// hit is a back face (leaving a volume) starts inside that volume.
fn inside_set(bvh: &Bvh, positions: &[f32], normals: &[f32], height: f64) -> Vec<bool> {
    let eps = height * 1e-4;
    (0..positions.len() / 3).into_par_iter().map(|v| {
        let p = vtx(positions, v);
        let n = norm(vtx(normals, v));
        match bvh.raycast(add(p, scale(n, eps)), n, 0.0, height) {
            Some(h) => { let f = bvh.face(h.face); !f.contains(&(v as u32)) && dot(face_normal(positions, f), n) > 0.0 }
            None => false,
        }
    }).collect()
}

fn vtx(a: &[f32], v: usize) -> V3 { [a[3 * v] as f64, a[3 * v + 1] as f64, a[3 * v + 2] as f64] }
fn face_normal(p: &[f32], f: [u32; 3]) -> V3 { let (a, b, c) = (vtx(p, f[0] as usize), vtx(p, f[1] as usize), vtx(p, f[2] as usize)); cross(sub(b, a), sub(c, a)) }

/// Depth estimate for a buried vertex: the nearest exit (back-face hit) over
/// six directions around its normal, and the bone owning that surface.
fn depth_estimate(bvh: &Bvh, positions: &[f32], normals: &[f32], owner: &[usize], v: usize, height: f64) -> Option<(f64, usize)> {
    let p = vtx(positions, v);
    let n = norm(vtx(normals, v));
    let t1 = norm(if n[0].abs() < 0.9 { cross(n, [1.0, 0.0, 0.0]) } else { cross(n, [0.0, 1.0, 0.0]) });
    let t2 = cross(n, t1);
    let mut best: Option<(f64, usize)> = None;
    for d in [n, scale(n, -1.0), t1, scale(t1, -1.0), t2, scale(t2, -1.0)] {
        let Some(h) = bvh.raycast(p, d, height * 1e-4, height) else { continue };
        let f = bvh.face(h.face);
        if f.contains(&(v as u32)) || dot(face_normal(positions, f), d) <= 0.0 { continue; }
        if best.map_or(true, |b| h.t < b.0) { best = Some((h.t, owner[f[0] as usize])); }
    }
    best
}

/// Interpenetration and stretch/pinch at `frames` evenly spaced times of
/// each clip.
pub fn deformation(asset: &Asset, clips: &[Clip], frames: usize) -> Value {
    let owner = dominant_bone(asset);
    let name = |b: usize| asset.bones[b].name.clone();
    let (lo, hi) = gb_rig::asset::bounds_of(&asset.positions);
    let height = (hi[1] - lo[1]).max(1e-9);
    let es = edges(&asset.indices);
    let rest_len: Vec<f64> = es.iter().map(|&(a, b)| dist(&asset.positions, a, b)).collect();
    // Ignore very short edges: a tiny absolute change gives a meaningless ratio.
    let min_len = { let mut l = rest_len.clone(); l.sort_by(f64::total_cmp); l[l.len() / 2] * 0.25 };
    // Vertices inside the surface at rest are parts embedded by design (eyes, ear roots).
    let rest_inside = inside_set(&Bvh::new(&asset.positions, &asset.indices), &asset.positions, &asset.normals, height);
    let embedded = rest_inside.iter().filter(|&&x| x).count();
    let mut per_clip: BTreeMap<String, Value> = BTreeMap::new();
    for c in clips {
        let mut entry = json!({"maxStretch": {"ratio": 1.0}, "maxPinch": {"ratio": 1.0}, "interpenetration": {"vertices": 0}});
        for i in 0..frames {
            let t = c.duration * i as f64 / frames as f64;
            let (wq, wp) = pose_at(asset, Some(c), t);
            let (pos, nrm) = skin_vertices(asset, &wq, &wp);
            let (mut smax, mut smin) = ((1.0f64, 0usize), (1.0f64, 0usize));
            for (k, &(a, b)) in es.iter().enumerate() {
                if rest_len[k] < min_len { continue; }
                let ratio = dist(&pos, a, b) / rest_len[k];
                if ratio > smax.0 { smax = (ratio, k); }
                if ratio < smin.0 { smin = (ratio, k); }
            }
            if smax.0 > entry["maxStretch"]["ratio"].as_f64().unwrap() { entry["maxStretch"] = json!({"ratio": r(smax.0), "time": r(t), "bone": name(owner[es[smax.1].0 as usize])}); }
            if smin.0 < entry["maxPinch"]["ratio"].as_f64().unwrap() { entry["maxPinch"] = json!({"ratio": r(smin.0), "time": r(t), "bone": name(owner[es[smin.1].0 as usize])}); }
            // Newly buried vertices (not inside at rest).
            let bvh = Bvh::new(&pos, &asset.indices);
            let inside = inside_set(&bvh, &pos, &nrm, height);
            let fresh: Vec<usize> = (0..inside.len()).filter(|&v| inside[v] && !rest_inside[v]).collect();
            if fresh.len() as u64 > entry["interpenetration"]["vertices"].as_u64().unwrap() {
                let depths: Vec<(usize, Option<(f64, usize)>)> = fresh.par_iter().map(|&v| (v, depth_estimate(&bvh, &pos, &nrm, &owner, v, height))).collect();
                let mut pairs: HashMap<(usize, usize), (f64, usize)> = HashMap::new();
                let mut deepest = 0f64;
                for (v, d) in &depths {
                    let Some((d, into)) = d else { continue };
                    deepest = deepest.max(*d);
                    let e = pairs.entry((owner[*v], *into)).or_insert((0.0, 0));
                    e.0 = e.0.max(*d);
                    e.1 += 1;
                }
                let mut worst: Vec<((usize, usize), (f64, usize))> = pairs.into_iter().collect();
                worst.sort_by(|x, y| y.1 .0.total_cmp(&x.1 .0).then(x.0.cmp(&y.0)));
                worst.truncate(5);
                entry["interpenetration"] = json!({"vertices": fresh.len(), "time": r(t), "depthEstimate": r(deepest), "depthOfHeight": r(deepest / height),
                    "worst": worst.iter().map(|((a, b), (d, n))| json!({"bone": name(*a), "into": name(*b), "vertices": n, "depthEstimate": r(*d)})).collect::<Vec<_>>()});
            }
        }
        per_clip.insert(c.name.clone(), entry);
    }
    json!({"framesPerClip": frames, "embeddedAtRest": embedded, "clips": per_clip,
           "note": "Stretch/pinch: deformed/rest edge length (edges under a quarter of the median ignored). Interpenetration: vertices that move inside the surface during the clip (embedded-at-rest parts excluded); depth estimated as the nearest exit over six directions, in the asset's units (metres in a build)."})
}

/// Orthographic coverage mask of a mesh on two axes, inside `lo..hi`.
fn mask(pos: &[f32], idx: &[u32], ax: (usize, usize), lo: [f64; 2], hi: [f64; 2], n: usize) -> Vec<bool> {
    let mut m = vec![false; n * n];
    let s = [n as f64 / (hi[0] - lo[0]), n as f64 / (hi[1] - lo[1])];
    let p = |i: u32| { let i = 3 * i as usize; [(pos[i + ax.0] as f64 - lo[0]) * s[0], (hi[1] - pos[i + ax.1] as f64) * s[1]] };
    for t in idx.chunks_exact(3) {
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-12 { continue; }
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let x1 = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as usize).min(n);
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let y1 = (a[1].max(b[1]).max(c[1]).ceil().max(0.0) as usize).min(n);
        for y in y0..y1 { for x in x0..x1 {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
            let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
            if w0 >= 0.0 && w1 >= 0.0 && w0 + w1 <= 1.0 { m[y * n + x] = true; }
        } }
    }
    m
}

/// Silhouette difference of each LOD against LOD0 (rest pose), side/front/top,
/// as the share of LOD0's silhouette area that differs.
pub fn lod_silhouettes(lods: &[Lod]) -> Value {
    const N: usize = 384;
    if lods.is_empty() { return Value::Null; }
    let (lo, hi) = gb_rig::asset::bounds_of(&lods[0].positions);
    let views = [("side", (2usize, 1usize)), ("front", (0, 1)), ("top", (0, 2))];
    let out: Vec<Value> = lods.iter().enumerate().skip(1).map(|(i, l)| {
        let mut v = serde_json::Map::new();
        for (name, ax) in views {
            let pad = 0.03 * (hi[ax.0] - lo[ax.0]).max(hi[ax.1] - lo[ax.1]);
            let (l0, h0) = ([lo[ax.0] - pad, lo[ax.1] - pad], [hi[ax.0] + pad, hi[ax.1] + pad]);
            let a = mask(&lods[0].positions, &lods[0].indices, ax, l0, h0, N);
            let b = mask(&l.positions, &l.indices, ax, l0, h0, N);
            let area = a.iter().filter(|&&x| x).count().max(1);
            let diff = a.iter().zip(&b).filter(|(x, y)| x != y).count();
            v.insert(name.into(), json!(r(diff as f64 / area as f64)));
        }
        json!({"lod": i, "triangles": l.indices.len() / 3, "silhouetteDifference": v})
    }).collect();
    json!({"resolution": N, "lods": out, "note": "Share of LOD0's silhouette area that differs, per view."})
}

/// Proportion ratios on the asset, each over body length (the trunk's
/// front-to-back extent). Measure the same spans on the reference to compare.
pub fn proportions(asset: &Asset) -> Value {
    let owner = dominant_bone(asset);
    let lay = &asset.layout;
    let trunk_names = &lay.trunk.names;
    let is_neck = |n: &str| n.contains("neck");
    let head_name = trunk_names.iter().rev().find(|n| n.contains("head")).cloned();
    let body: Vec<usize> = trunk_names.iter().filter(|n| !is_neck(n) && Some(*n) != head_name.as_ref()).filter_map(|n| asset.bone_index.get(n).map(|&i| i as usize)).collect();
    let extent = |bones: &dyn Fn(usize) -> bool| -> Option<([f64; 3], [f64; 3])> {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let mut any = false;
        for v in 0..owner.len() {
            if !bones(owner[v]) { continue; }
            any = true;
            for k in 0..3 { let p = asset.positions[3 * v + k] as f64; lo[k] = lo[k].min(p); hi[k] = hi[k].max(p); }
        }
        any.then_some((lo, hi))
    };
    let Some((blo, bhi)) = extent(&|b| body.contains(&b)) else { return json!({"note": "no trunk vertices"}) };
    let length = (bhi[2] - blo[2]).max(1e-9);
    let ground = gb_rig::asset::bounds_of(&asset.positions).0[1];
    let mut out = serde_json::Map::new();
    let mut put = |k: &str, v: f64, how: &str| { out.insert(k.into(), json!({"ratio": r(v / length), "span": r(v), "measure": how})); };
    put("withers_height", bhi[1] - ground, "ground to top of trunk");
    put("body_depth", bhi[1] - blo[1], "top to bottom of trunk");
    if let Some(h) = head_name.as_ref().and_then(|n| asset.bone_index.get(n)) {
        let h = *h as usize;
        if let Some((lo, hi)) = extent(&|b| b == h) { put("head_length", hi[2] - lo[2], "back of skull to nose tip"); }
    }
    let neck: Vec<usize> = trunk_names.iter().filter(|n| is_neck(n)).filter_map(|n| asset.bone_index.get(n).map(|&i| i as usize)).collect();
    if neck.len() > 0 {
        let first = &asset.bones[neck[0]].rest;
        if let Some(h) = head_name.as_ref().and_then(|n| asset.bone_index.get(n)) { put("neck_length", len(sub(asset.bones[*h as usize].rest, *first)), "neck base to skull joint"); }
    }
    for (key, l) in &lay.limbs {
        let joints = &l.joints;
        match l.role.as_str() {
            "foreleg" | "hindleg" if l.side >= 0.0 => {
                put(&format!("{}_height", l.role), joints[0][1] - ground, "ground to shoulder/hip joint");
                let reach: f64 = joints.windows(2).map(|w| len(sub(w[1], w[0]))).sum();
                put(&format!("{}_length", l.role), reach, "sum of leg segments");
            }
            "tail" => { put("tail_length", joints.windows(2).map(|w| len(sub(w[1], w[0]))).sum(), "sum of tail segments"); }
            _ => { let _ = key; }
        }
    }
    let ear: Vec<usize> = asset.bones.iter().enumerate().filter(|(_, b)| b.name.starts_with("ear") && !b.name.ends_with("_R")).map(|(i, _)| i).collect();
    if !ear.is_empty() {
        if let Some((lo, hi)) = extent(&|b| ear.contains(&b)) { put("ear_length", (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max), "longest extent of one ear"); }
    }
    json!({"bodyLength": r(length), "ratios": out, "note": "Each ratio is span / body length. Measure the same spans on the reference (same endpoints, same view) and compare by eye; no thresholds."})
}

/// Asset ratios next to reference ratios supplied by the agent ({name: ratio}).
pub fn compare_proportions(asset: &Value, reference: &Value) -> Value {
    let mut rows = serde_json::Map::new();
    if let Some(refs) = reference.as_object() {
        for (k, v) in refs {
            let Some(want) = v.as_f64().or_else(|| v["ratio"].as_f64()) else { continue };
            let have = asset["ratios"][k]["ratio"].as_f64();
            rows.insert(k.clone(), json!({"reference": want, "asset": have, "assetOverReference": have.map(|h| r(h / want))}));
        }
    }
    Value::Object(rows)
}

/// Motion against anatomy: clips that a body plan can't plausibly carry
/// (stock strides on flippers, long bodies on very short legs, a two-legged
/// gait on forelimbs alone) and expected clips the rig lacks, each with the
/// fix. No thresholds on pass/fail: notes for the agent to judge.
pub fn motion_fit(asset: &gb_rig::Asset, recipe: &gb_core::Recipe, clips: &[Clip]) -> serde_json::Value {
    use serde_json::json;
    let Ok(rig) = gb_motion::anim::AnimRig::from_asset(asset, recipe) else { return json!(null) };
    let limb_spec = |uid: &str| recipe.limbs().iter().find(|l| gb_core::json::s(l, "uid") == Some(uid)).cloned().unwrap_or(serde_json::Value::Null);
    let legs: Vec<&gb_motion::anim::rig::LimbInfo> = rig.limbs.iter().filter(|l| l.role == "leg").collect();
    let paddle_words = ["flipper", "fin", "paddle", "swim", "web"];
    let paddled: Vec<String> = legs.iter().filter(|l| {
        let spec = limb_spec(&l.uid);
        let tip = spec.get("tip").cloned().unwrap_or(serde_json::Value::Null);
        let id = gb_core::json::s(&tip, "part").unwrap_or("");
        l.motion_cap.as_deref() == Some("paddle") || paddle_words.iter().any(|w| id.contains(w) || l.uid.contains(w))
            || gb_core::json::s(&tip["params"], "cap") == Some("paddle")
    }).map(|l| l.key.clone()).collect();
    let short = rig.leg_len > 0.0 && rig.leg_len < 0.25 * rig.body_len;
    let roles: Vec<String> = recipe.limbs().iter().filter_map(|l| gb_core::json::s(l, "role").map(str::to_string)).collect();
    let fore_only = !legs.is_empty() && roles.iter().any(|r| r == "foreleg") && !roles.iter().any(|r| r == "hindleg" || r == "leg" || r == "midleg");
    let mut per = serde_json::Map::new();
    for c in clips {
        let base = c.report["base"].as_str().unwrap_or(&c.name).to_string();
        let gait = matches!(base.split('_').next().unwrap_or(""), "walk" | "run" | "trot" | "gallop");
        let authored = c.report["authored"].as_bool() == Some(true);
        let mut notes: Vec<String> = vec![];
        if gait && !authored {
            if !paddled.is_empty() { notes.push(format!("{} end in paddles: a stock stride reads as walking on flippers. Author how this animal moves on land (motion.clips.NAME with base {base:?}, style and overlay), or use swim", paddled.join(", "))); }
            if short { notes.push(format!("legs are {:.0}% of the body length: a stock stride barely moves this body. Author a heavier gait (style: stride, bob; overlay: spine_arch) or use crawl", 100.0 * rig.leg_len / rig.body_len)); }
            if fore_only { notes.push("only forelimbs touch the ground: the two-legged gait steps on them like a biped. Author a gait that drags or humps the body (offsets in phase, overlay spine_arch, body_pitch)".into()); }
        }
        if !notes.is_empty() { per.insert(c.name.clone(), json!(notes)); }
    }
    let have: Vec<&str> = clips.iter().map(|c| c.name.as_str()).collect();
    let missing: Vec<String> = gb_core::json::arr(recipe.get("expectations"), "clips").iter().filter_map(|v| v.as_str()).filter(|n| !have.contains(n)).map(|n| format!("{n}: not playable by this rig; declare it in motion.clips (base + style/overlay, or tracks)")).collect();
    json!({"clips": per, "missing": missing, "anatomy": {"legs": legs.len(), "paddleLegs": paddled, "legOfBody": if rig.body_len > 0.0 { round_dp(rig.leg_len / rig.body_len, 3) } else { 0.0 }, "forelimbsOnly": fore_only}})
}
