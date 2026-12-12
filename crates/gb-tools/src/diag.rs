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
pub(crate) fn dominant_bone(asset: &Asset) -> Vec<usize> {
    (0..asset.vertex_count()).map(|v| {
        let mut best = (0usize, -1f32);
        for k in 0..4 { let w = asset.skin_weight[4 * v + k]; if w > best.1 { best = (asset.skin_index[4 * v + k] as usize, w); } }
        best.0
    }).collect()
}

pub(crate) fn edges(indices: &[u32]) -> Vec<(u32, u32)> {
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
pub(crate) fn inside_set(bvh: &Bvh, positions: &[f32], normals: &[f32], height: f64) -> Vec<bool> {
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

/// The bone hierarchy at rest: ancestor chains, heads and tails.
pub(crate) struct Skeleton { chains: Vec<Vec<usize>>, heads: Vec<V3>, tails: Vec<V3> }

impl Skeleton {
    pub(crate) fn new(asset: &Asset) -> Self {
        let nb = asset.bones.len();
        let chains: Vec<Vec<usize>> = (0..nb).map(|mut b| { let mut c = vec![b]; while let Some(p) = asset.bones[b].parent { c.push(p); b = p; } c }).collect();
        let heads: Vec<V3> = asset.bones.iter().map(|b| b.rest).collect();
        // A bone ends at its first child; a leaf continues its parent's direction a little.
        let tails = (0..nb).map(|b| match (0..nb).find(|&c| asset.bones[c].parent == Some(b)) {
            Some(c) => heads[c],
            None => match asset.bones[b].parent { Some(p) => add(heads[b], scale(sub(heads[b], heads[p]), 0.25)), None => heads[b] },
        }).collect();
        Skeleton { chains, heads, tails }
    }
    /// Links between two bones through their common ancestor.
    pub(crate) fn dist(&self, a: usize, b: usize) -> usize {
        for (i, x) in self.chains[a].iter().enumerate() { if let Some(j) = self.chains[b].iter().position(|y| y == x) { return i + j; } }
        usize::MAX
    }
    /// Joints on the path between two bones (bone heads, common ancestor included).
    fn path_heads(&self, a: usize, b: usize) -> Vec<V3> {
        for (i, x) in self.chains[a].iter().enumerate() {
            if let Some(j) = self.chains[b].iter().position(|y| y == x) {
                return self.chains[a][..=i].iter().chain(&self.chains[b][..j]).map(|&k| self.heads[k]).collect();
            }
        }
        vec![]
    }
}

/// Where each bone ends: its first child's head; a bone with no child ends
/// where its own skin ends along its direction.
fn bone_tails(asset: &Asset, owner: &[usize], sk: &Skeleton) -> Vec<V3> {
    let nb = asset.bones.len();
    let mut tails = sk.tails.clone();
    for b in 0..nb {
        if (0..nb).any(|c| asset.bones[c].parent == Some(b)) { continue; }
        let Some(p) = asset.bones[b].parent else { continue };
        let d = norm(sub(sk.heads[b], sk.heads[p]));
        let ext = (0..owner.len()).filter(|&v| owner[v] == b).map(|v| dot(sub(vtx(&asset.positions, v), sk.heads[b]), d)).fold(0.0, f64::max);
        if ext > 0.0 { tails[b] = add(sk.heads[b], scale(d, ext)); }
    }
    tails
}

/// Rest heads and tails of every bone, and the dominant bone of each vertex.
pub fn bone_frames(asset: &Asset) -> (Vec<V3>, Vec<V3>, Vec<usize>) {
    let owner = dominant_bone(asset);
    let sk = Skeleton::new(asset);
    let tails = bone_tails(asset, &owner, &sk);
    (sk.heads.clone(), tails, owner)
}

/// Uids of the recipe's appendages: every limb, and every part that owns a
/// bone (ears, horns, antennae, tufts, chained parts) except body sections: a
/// part mounted on the spine that other parts are mounted `on` (a head or
/// skull carrying ears and horns).
pub fn appendages(recipe: &gb_core::Recipe, asset: &Asset) -> Vec<String> {
    let parts = recipe.parts();
    let owns = |u: &str| asset.bones.iter().any(|b| b.name == u || b.name.starts_with(&format!("{u}_")));
    let section = |p: &Value| p["on"].is_null() && p["onLimb"].is_null() && !p["params"]["chain"].is_array()
        && parts.iter().any(|q| q["on"].as_str() == p["uid"].as_str());
    recipe.limbs().iter().filter_map(|x| x["uid"].as_str().map(String::from))
        .chain(parts.iter().filter(|p| !section(p)).filter_map(|p| p["uid"].as_str()).filter(|u| owns(u)).map(String::from))
        .collect()
}

/// Where the rest pose fuses an appendage to something it should stand clear
/// of. Appendages are the recipe's limbs (legs, arms, wings, fins, tails) and
/// bone-owning parts other than the head (`appendages`); each bone named
/// `UID` or `UID_...` under an appendage's root belongs to it. An appendage may share skin with the body or another appendage only
/// around its root: by default the first third of its first bone (a shoulder, a
/// hip, a fin along its base, a tail where it leaves the rump). Skin shared
/// further out (an arm along the flank, an elbow on the chest, wings lying on
/// each other) is fusion: the clay merged them at rest and skinning will drag
/// one with the other. Where the animal's limb stands free, the fix is a rest
/// pose with it spread clear; where its upper limb lies inside the body, the
/// limb's `rootReach` declares how far (the root then reaches that far along
/// the first bone, for clay, skin and this check alike). Reported per bone pair with
/// the seam's vertex count, its reach from the appendage root and where it is.
pub fn rest_fusion(asset: &Asset, appendages: &[String]) -> Value {
    rest_fusion_scaled(asset, appendages, 1.0)
}

/// The layout remains in recipe units even when the export mesh is in metres.
pub fn rest_fusion_scaled(asset: &Asset, appendages: &[String], units_per_recipe_unit: f64) -> Value {
    let owner = dominant_bone(asset);
    let sk = Skeleton::new(asset);
    let nb = asset.bones.len();
    let (lo, hi) = gb_rig::asset::bounds_of(&asset.positions);
    let height = (hi[1] - lo[1]).max(1e-9);
    // Appendage root of each bone: climb while the parent carries the same uid
    // (the longest uid that names the bone, or that it starts with).
    let prefix = |b: usize| {
        let n = &asset.bones[b].name;
        // A limb's girdle is body: it lies inside the trunk by design.
        if gb_parts::limb::is_girdle(n) { return None; }
        appendages.iter().filter(|u| n == *u || n.starts_with(&format!("{u}_"))).max_by_key(|u| u.len())
            .filter(|u| !asset.layout.continuous.contains(u.as_str())).cloned()
    };
    let own_root = |b: usize| -> Option<usize> {
        let pf = prefix(b)?;
        let mut r = b;
        while let Some(p) = asset.bones[r].parent { if prefix(p).as_ref() == Some(&pf) { r = p; } else { break; } }
        Some(r)
    };
    // A part mounted on an appendage (a tuft on a tail, a claw on a paw) is part
    // of the outermost appendage it hangs from.
    let root: Vec<Option<usize>> = (0..nb).map(|b| sk.chains[b].iter().filter_map(|&a| own_root(a)).last()).collect();
    let tails = bone_tails(asset, &owner, &sk);
    // The root reaches as far along the first bone as the clay joins it to
    // the body (`rootReach`, a third by default): the same rule as clay and skin.
    let joins: HashMap<_, _> = asset.layout.join_bones.iter().zip(&asset.layout.joins).collect();
    let near_root = |rt: usize, p: V3| {
        if let Some(j) = joins.get(&asset.bones[rt].name) {
            // Use the actual clay axis, including single-bone parts and roots
            // whose skin pivot moved after meshing. Ground is already scaled.
            let root = add(scale(j.root, units_per_recipe_unit), [0.0, asset.ground, 0.0]);
            return dot(sub(p, root), j.axis) <= j.reach * units_per_recipe_unit;
        }
        let axis = sub(tails[rt], sk.heads[rt]);
        dot(sub(p, sk.heads[rt]), axis) <= dot(axis, axis) / 3.0
    };
    let mut seams: BTreeMap<(usize, usize), (std::collections::BTreeSet<usize>, f64, V3)> = BTreeMap::new();
    for (a, b) in edges(&asset.indices) {
        let (x, y) = (owner[a as usize], owner[b as usize]);
        if x == y || root[x] == root[y] { continue; }
        for v in [a as usize, b as usize] {
            let p = vtx(&asset.positions, v);
            if [root[x], root[y]].iter().flatten().any(|&rt| near_root(rt, p)) { continue; }
            let off = [root[x], root[y]].iter().flatten().map(|&rt| len(sub(p, sk.heads[rt]))).fold(f64::INFINITY, f64::min);
            let e = seams.entry((x.min(y), x.max(y))).or_insert((Default::default(), 0.0, p));
            e.0.insert(v);
            if off > e.1 { e.1 = off; e.2 = p; }
        }
    }
    let mut out: Vec<Value> = seams.into_iter().filter(|(_, s)| s.0.len() >= 3).map(|((a, b), (vs, off, at))| json!({
        "bone": asset.bones[a].name, "with": asset.bones[b].name, "vertices": vs.len(),
        "reach": r(off), "reachOfHeight": r(off / height), "at": [r(at[0]), r(at[1]), r(at[2])],
    })).collect();
    // Rounding absolute distances before sorting created scale-dependent ties.
    out.sort_by(|x, y| y["reachOfHeight"].as_f64().unwrap().total_cmp(&x["reachOfHeight"].as_f64().unwrap()));
    json!({"fused": out, "note": "An appendage (limb, wing, fin, tail, ear, horn, antenna or other boned part) sharing skin with the body or another appendage beyond its root, at rest; `at` is the farthest point of the seam from the appendage root. Where the animal's limb stands free there, pose it clear (spread from the body and from its neighbours) or slim the shapes that meet. Where the animal's upper limb really lies inside the body that far (a quadruped's upper arm or thigh, a bird's thigh, a flipper to the wrist), declare it: rootReach on the limb, out to where the limb comes free (describe --part chain)."})
}

/// Stricter inside test and depth for clipping. A vertex is inside only if the
/// nearest hit along its normal and along two rays tilted 35 degrees from it are
/// all back faces (one ray slipping through a crack between triangles cannot
/// flag it). Depth is the nearest exit over six directions, counting a direction
/// only when its nearest hit is a back face; the bone owns that face.
pub(crate) fn confirmed_depth(bvh: &Bvh, positions: &[f32], normals: &[f32], owner: &[usize], v: usize, height: f64) -> Option<(f64, usize)> {
    let p = vtx(positions, v);
    let n = norm(vtx(normals, v));
    let t1 = norm(if n[0].abs() < 0.9 { cross(n, [1.0, 0.0, 0.0]) } else { cross(n, [0.0, 1.0, 0.0]) });
    let t2 = cross(n, t1);
    let eps = height * 1e-4;
    let first = |d: V3| -> Option<(f64, bool, usize)> {
        let h = bvh.raycast(add(p, scale(d, eps)), d, 0.0, height)?;
        let f = bvh.face(h.face);
        if f.contains(&(v as u32)) { return None; }
        Some((h.t, dot(face_normal(positions, f), d) > 0.0, owner[f[0] as usize]))
    };
    let (c, s) = (35f64.to_radians().cos(), 35f64.to_radians().sin());
    for d in [n, norm(add(scale(n, c), scale(t1, s))), norm(add(scale(n, c), scale(t2, -s)))] {
        if !matches!(first(d), Some((_, true, _))) { return None; }
    }
    let mut best: Option<(f64, usize)> = None;
    for d in [n, scale(n, -1.0), t1, scale(t1, -1.0), t2, scale(t2, -1.0)] {
        if let Some((t, true, b)) = first(d) { if best.map_or(true, |x| t < x.0) { best = Some((t, b)); } }
    }
    best
}

/// Keep the deepest qualifying frame together with the sample that
/// determined its depth. A one-vertex outlier cannot borrow another frame's count.
#[derive(Default)]
struct ClipEvent {
    from: f64,
    to: f64,
    time: f64,
    count: usize,
    median: f64,
    vertex: usize,
    deepest: f64,
}

impl ClipEvent {
    fn observe(&mut self, t: f64, sorted: &[(f64, usize)], voxel: f64) {
        if sorted.len() < 3 { return; }
        let (median, vertex) = sorted[sorted.len() / 2];
        if median < voxel { return; }
        if self.count == 0 { self.from = t; }
        self.to = t;
        if (median, sorted.len()) > (self.median, self.count) {
            self.time = t;
            self.count = sorted.len();
            self.median = median;
            self.vertex = vertex;
            self.deepest = sorted.last().unwrap().0;
        }
    }
}

/// Classified clipping per clip. Every vertex that moves inside the surface (or
/// below the floor) is sorted by what it went into:
/// - `joint`: its own bone, or a part at most three bones away with the vertex
///   (at rest) near a joint on the path between them, within 8% of the height
///   (a thigh folding into the hip and flank). Expected at a bend; only volume
///   loss matters.
/// - `fused`: any other part sharing skin with it at rest (an arm hanging
///   against the flank, overlapping wings). The rest pose fuses them.
/// - `collision`: a part it did not touch at rest (legs crossing, a hand into
///   a thigh, an arm into the head). The motion brings them together.
/// - `ground`: below the rest floor, on a part that does not stand on it.
/// Collision and ground are reported as events per bone pair with the time
/// span and the frame with the deepest median of at least three vertices. Events
/// shallower than `voxel` (the clay resolution, in asset units) cannot show and
/// are left out. Samples `rate` times per second of clip (at least `min_frames`).
pub fn clipping(asset: &Asset, clips: &[Clip], rate: f64, min_frames: usize, voxel: f64) -> Value {
    let owner = dominant_bone(asset);
    let nb = asset.bones.len();
    let name = |b: usize| asset.bones[b].name.clone();
    let (lo, hi) = gb_rig::asset::bounds_of(&asset.positions);
    let height = (hi[1] - lo[1]).max(1e-9);
    let ground = lo[1];
    let sk = Skeleton::new(asset);
    let tree_dist = |a: usize, b: usize| sk.dist(a, b);
    let path_heads = |a: usize, b: usize| sk.path_heads(a, b);
    // Bone regions that share a mesh edge at rest are one skin.
    let mut joined = std::collections::HashSet::new();
    for (a, b) in edges(&asset.indices) {
        let (x, y) = (owner[a as usize], owner[b as usize]);
        if x != y { joined.insert((x.min(y), x.max(y))); }
    }
    // A fold sits at the joint the two parts share: a buried vertex within
    // `reach` of a joint on a short path between its bone and the one it entered.
    let reach = 0.08 * height;
    let kind = |a: usize, b: usize, v: usize| -> &'static str {
        if a == b { return "joint"; }
        let p = vtx(&asset.positions, v);
        if tree_dist(a, b) <= 3 && path_heads(a, b).iter().any(|h| len(sub(p, *h)) <= reach) { return "joint"; }
        if joined.contains(&(a.min(b), a.max(b))) { "fused" } else { "collision" }
    };
    // Parts that stand on the floor at rest (feet, hooves, a belly) may touch it.
    let tol = 0.01 * height;
    let mut contact = vec![false; nb];
    for v in 0..asset.vertex_count() { if (asset.positions[3 * v + 1] as f64) < ground + 2.0 * tol { contact[owner[v]] = true; } }
    let rest_inside = inside_set(&Bvh::new(&asset.positions, &asset.indices), &asset.positions, &asset.normals, height);

    let mut out = BTreeMap::new();
    for c in clips {
        let frames = min_frames.max((c.duration * rate).ceil() as usize);
        // Swimming and flying clips have no floor.
        let grounded = c.report["grounded"].as_bool().unwrap_or(true);
        // kind -> (max vertices in one frame, time of it, deepest)
        let mut summary: BTreeMap<&str, (usize, f64, f64)> = BTreeMap::new();
        let mut events: BTreeMap<(&str, usize, usize), ClipEvent> = BTreeMap::new();
        for i in 0..frames {
            let t = c.duration * i as f64 / frames as f64;
            let (wq, wp) = pose_at(asset, Some(c), t);
            let (pos, nrm) = skin_vertices(asset, &wq, &wp);
            let bvh = Bvh::new(&pos, &asset.indices);
            let inside = inside_set(&bvh, &pos, &nrm, height);
            let fresh: Vec<usize> = (0..inside.len()).filter(|&v| inside[v] && !rest_inside[v]).collect();
            let depths: Vec<(usize, Option<(f64, usize)>)> = fresh.par_iter().map(|&v| (v, confirmed_depth(&bvh, &pos, &nrm, &owner, v, height))).collect();
            // Depths per (kind, bone, into); the median is robust to a single
            // vertex wedged between two close surfaces.
            let mut frame: BTreeMap<(&str, usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
            for (v, d) in &depths {
                let Some((d, into)) = d else { continue };
                frame.entry((kind(owner[*v], *into, *v), owner[*v], *into)).or_default().push((*d, *v));
            }
            for v in (0..pos.len() / 3).filter(|_| grounded) {
                let below = ground - pos[3 * v + 1] as f64;
                if below > tol && !contact[owner[v]] { frame.entry(("ground", owner[v], owner[v])).or_default().push((below, v)); }
            }
            let mut per_kind: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
            for (&(k, a, b), ds) in frame.iter_mut() {
                ds.sort_by(|x, y| x.0.total_cmp(&y.0));
                let s = per_kind.entry(k).or_insert((0, 0.0));
                s.0 += ds.len();
                s.1 = s.1.max(ds[ds.len() / 2].0);
                if k == "collision" || k == "ground" {
                    events.entry((k, a, b)).or_default().observe(t, ds, voxel);
                }
            }
            for (k, (n, d)) in per_kind {
                let s = summary.entry(k).or_insert((0, 0.0, 0.0));
                if (n, d) > (s.0, s.2) { *s = (n, t, d); }
            }
        }
        let mut entry = serde_json::Map::new();
        for k in ["joint", "fused", "collision", "ground"] {
            let (n, t, d) = summary.get(k).copied().unwrap_or((0, 0.0, 0.0));
            entry.insert(k.into(), json!({"vertices": n, "time": r(t), "medianDepth": r(d), "depthOfHeight": r(d / height)}));
        }
        // Optimize against every qualifying event before limiting the report.
        for k in ["collision", "ground"] {
            let depth = events.iter().filter(|((kind, _, _), _)| *kind == k)
                .map(|(_, p)| p.median).fold(0.0, f64::max);
            entry[k]["maxDepthOfHeight"] = json!(depth / height);
        }
        let mut ev: Vec<Value> = events.iter().filter(|(_, p)| p.count > 0).map(|(&(k, a, b), p)| {
            let mut e = json!({"kind": k, "bone": name(a), "from": p.from, "to": p.to, "peakVertices": p.count,
                "peakTime": p.time,
                "medianVertex": p.vertex, "depth": r(p.median), "depthOfHeight": r(p.median / height), "deepestVertex": r(p.deepest)});
            if k == "collision" { e["into"] = json!(name(b)); }
            e
        }).collect();
        ev.sort_by(|x, y| y["depthOfHeight"].as_f64().unwrap().total_cmp(&x["depthOfHeight"].as_f64().unwrap()));
        ev.truncate(12);
        entry.insert("events".into(), json!(ev));
        entry.insert("frames".into(), json!(frames));
        out.insert(c.name.clone(), Value::Object(entry));
    }
    json!({"clips": out, "note": "joint: folding into a part near the joint they share (expected at a bend). fused: folding into a farther part it shares skin with at rest (the rest pose fuses them: give clearance, or, for an upper limb enclosed in the body, rig its skin: describe --part chain). collision: entering a part it did not touch at rest (fix the motion). ground: a non-contact part below the rest floor. Events need 3+ vertices with a median depth of at least one voxel in the same frame. Peak time and vertex count refer to the deepest qualifying median."})
}

#[cfg(test)]
mod clipping_tests {
    use super::*;

    #[test]
    fn root_clearance_is_independent_of_export_scale() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/beagle/recipe.json");
        let mut recipe = gb_core::Recipe::load(&path).unwrap();
        recipe.0["limbs"][0]["rootReach"] = json!(0.5);
        let mut asset = gb_rig::assemble(&recipe, &Default::default()).unwrap();
        let apps = appendages(&recipe, &asset);
        let seams = |a: &Asset, scale| {
            let report = rest_fusion_scaled(a, &apps, scale);
            report["fused"].as_array().unwrap().iter().map(|f|
                (f["bone"].clone(), f["with"].clone(), f["vertices"].clone(), f["reachOfHeight"].clone())
            ).collect::<Vec<_>>()
        };
        let before = seams(&asset, 1.0);
        assert!(!before.is_empty());
        gb_game::scale_asset(&mut asset, &mut [], 4.0);
        assert_eq!(before, seams(&asset, 4.0));
    }

    #[test]
    fn peak_requires_count_and_depth_at_the_same_time() {
        let mut event = ClipEvent::default();
        event.observe(0.0, &[(0.01, 1); 6], 0.02);
        event.observe(0.1, &[(0.12, 2)], 0.02);
        assert_eq!(event.count, 0);
        event.observe(0.2, &[(0.03, 3); 5], 0.02);
        event.observe(0.3, &[(0.02, 4), (0.07, 5), (0.08, 6)], 0.02);
        event.observe(0.4, &[(0.04, 7); 7], 0.02);
        assert_eq!((event.from, event.to, event.time), (0.2, 0.4, 0.3));
        assert_eq!((event.count, event.median, event.vertex, event.deepest), (3, 0.07, 5, 0.08));
    }
}
