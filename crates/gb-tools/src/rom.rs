//! Range-of-motion sweep: every joint of the rig bent, side-bent and twisted
//! one at a time from the rest pose, the way a rigger tests a skin before
//! animation. For each pose it measures the volume the skin keeps around the
//! joint. Linear blend skinning loses volume at any joint (a pinch inside a
//! bend, a candy-wrapper collapse in a twist); this finds where, and the
//! `rom` command renders each joint's poses so the picture can decide.
use crate::diag::bone_frames;
use gb_core::math::*;
use gb_motion::clip::{Channel, Clip, Track};
use gb_motion::{pose_at, skin_vertices};
use gb_game::bvh::Bvh;
use gb_rig::Asset;
use rayon::prelude::*;
use serde_json::{json, Value};

/// The six poses per joint, in clip order after the rest key.
pub const POSES: [&str; 6] = ["bend+", "bend-", "side+", "side-", "twist+", "twist-"];
/// Sweep angles in degrees (bend, side, twist) where the rig states no limit:
/// a limb joint (legs, arms), each bone of a chain (tails, fins, wings past
/// their root, antennae, chained parts: the chain spreads its bend over its
/// bones), the trunk (spine, neck, head), and the side bend and twist of a
/// limited hinge (a knee or elbow bends within its limits and barely turns).
pub const LIMB_DEG: [f64; 3] = [60.0, 30.0, 45.0];
pub const CHAIN_DEG: [f64; 3] = [30.0, 15.0, 20.0];
pub const TRUNK_DEG: [f64; 3] = [20.0, 20.0, 20.0];
pub const HINGE_DEG: [f64; 2] = [10.0, 15.0];

pub struct Joint {
    pub bone: usize,
    pub parent: usize,
    /// Axis (world, rest) and signed angle (radians) of each of the six poses.
    pub poses: [(V3, f64); 6],
    /// Where the range came from: limits (bendLimits or a library family), limb, chain or trunk.
    pub range: &'static str,
    /// The volume this joint's skinning blends: clay whose weight is split
    /// between the bones the joint moves and the rest, 4·W·(1−W) per sample.
    pub blend: f64,
    /// The joint's offset across the bone from the centre of its blend zone,
    /// as a share of the zone's radius. Linear blend skinning changes volume
    /// in proportion to the bend angle when the pivot is off that centre.
    pub pivot_offset: V3,
    pub zone_radius: f64,
    /// The smaller side of the joint: the clay it moves (W ≥ ½), or the rest
    /// when the joint moves most of the body. Volume change is a share of it.
    pub part: f64,
    /// Per vertex: the weight of the bones this joint moves.
    pub moved: Vec<f32>,
    /// Per bone: whether this joint moves it.
    pub bones: Vec<bool>,
    /// Whether the clay the joint moves is the smaller side.
    pub moves_less: bool,
    /// A limb root on a girdle: the girdle bone and the share of each turn
    /// it takes (the rig never turns the root alone).
    pub girdle: Option<(usize, f64)>,
}

/// Whether `p` is inside the closed surface: the nearest hit along each of
/// three skew rays is a back face (the ray leaves a volume). Majority vote.
fn inside(bvh: &Bvh, pos: &[f32], p: V3, far: f64) -> bool {
    const DIRS: [V3; 3] = [[0.577, 0.577, 0.577], [-0.267, 0.802, -0.534], [0.707, -0.408, 0.577]];
    DIRS.iter().filter(|d| match bvh.raycast(p, **d, 0.0, far) {
        Some(h) => { let f = bvh.face(h.face); let at = |i: u32| { let i = 3 * i as usize; [pos[i] as f64, pos[i + 1] as f64, pos[i + 2] as f64] };
            dot(cross(sub(at(f[1]), at(f[0])), sub(at(f[2]), at(f[0]))), **d) > 0.0 }
        None => false,
    }).count() >= 2
}

/// Interior samples of the clay on a grid (cell `h`), each with the skin
/// weights of its nearest surface vertex, and the cell volume.
struct Interior { verts: Vec<usize>, points: Vec<V3>, cell: f64 }

fn interior(asset: &Asset, cells: usize) -> Interior {
    let p = &asset.positions;
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for v in p.chunks_exact(3) { for k in 0..3 { lo[k] = lo[k].min(v[k] as f64); hi[k] = hi[k].max(v[k] as f64); } }
    let h = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max) / cells as f64;
    let n: Vec<usize> = (0..3).map(|k| ((hi[k] - lo[k]) / h).ceil() as usize + 1).collect();
    let bvh = Bvh::new(p, &asset.indices);
    let far = h * cells as f64 * 2.0;
    // Nearest surface vertex through a hash grid of cell 2h.
    let g = 2.0 * h;
    let key = |q: V3| [((q[0] - lo[0]) / g).floor() as i64, ((q[1] - lo[1]) / g).floor() as i64, ((q[2] - lo[2]) / g).floor() as i64];
    let mut grid: std::collections::HashMap<[i64; 3], Vec<usize>> = std::collections::HashMap::new();
    for v in 0..p.len() / 3 { grid.entry(key([p[3 * v] as f64, p[3 * v + 1] as f64, p[3 * v + 2] as f64])).or_default().push(v); }
    let nearest = |q: V3| -> usize {
        let c = key(q);
        let mut best = (f64::MAX, 0usize);
        for ring in 0i64.. {
            for dx in -ring..=ring { for dy in -ring..=ring { for dz in -ring..=ring {
                if dx.abs().max(dy.abs()).max(dz.abs()) != ring { continue; }
                for &v in grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let d = len2v(sub([p[3 * v] as f64, p[3 * v + 1] as f64, p[3 * v + 2] as f64], q));
                    if d < best.0 { best = (d, v); }
                }
            } } }
            // Anything in a further ring is at least `ring * g` away.
            if best.0 < (ring as f64 * g).powi(2) { break; }
        }
        best.1
    };
    let found: Vec<(usize, V3)> = (0..n[0] * n[1] * n[2]).into_par_iter().filter_map(|i| {
        let (a, b, c) = (i % n[0], (i / n[0]) % n[1], i / (n[0] * n[1]));
        let q = [lo[0] + (a as f64 + 0.5) * h, lo[1] + (b as f64 + 0.5) * h, lo[2] + (c as f64 + 0.5) * h];
        inside(&bvh, p, q, far).then(|| (nearest(q), q))
    }).collect();
    Interior { verts: found.iter().map(|f| f.0).collect(), points: found.iter().map(|f| f.1).collect(), cell: h * h * h }
}

fn len2v(a: V3) -> f64 { dot(a, a) }

/// Volume enclosed by a closed mesh (winding-weighted: where the skin passes
/// through itself the overlap counts twice, so a fold is not read as loss).
pub fn mesh_volume(p: &[f32], idx: &[u32]) -> f64 {
    idx.par_chunks_exact(3).map(|t| {
        let at = |i: u32| { let i = 3 * i as usize; [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64] };
        dot(at(t[0]), cross(at(t[1]), at(t[2]))) / 6.0
    }).sum()
}

/// Edges not shared by exactly two faces (0 for a closed surface).
pub fn open_edges(idx: &[u32]) -> usize {
    let mut e: Vec<(u32, u32)> = idx.chunks_exact(3).flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
    e.sort_unstable();
    let mut open = 0;
    let mut i = 0;
    while i < e.len() { let mut j = i; while j < e.len() && e[j] == e[i] { j += 1; } if j - i != 2 { open += 1; } i = j; }
    open
}

/// Every joint that moves skin: a bone with a parent that dominates some vertices.
pub fn joints(asset: &Asset, recipe: &gb_core::Recipe, appendages: &[String]) -> Vec<Joint> {
    let (heads, tails, owner) = bone_frames(asset);
    let nb = asset.bones.len();
    let mut count = vec![0usize; nb];
    for &o in &owner { count[o] += 1; }
    // The animator's limbs: their bones, roles and joint limits.
    let rig = gb_motion::anim::AnimRig::from_asset(asset, recipe).ok();
    let mut limb_of: Vec<Option<(usize, usize)>> = vec![None; nb];
    for (li, l) in rig.iter().flat_map(|r| r.limbs.iter().enumerate()) {
        for (k, &b) in l.bones.iter().enumerate() { if b < nb { limb_of[b] = Some((li, k)); } }
    }
    let is_app = |b: usize| {
        let mut c = Some(b);
        while let Some(i) = c {
            let n = &asset.bones[i].name;
            if appendages.iter().any(|u| n == u || n.starts_with(&format!("{u}_"))) { return true; }
            c = asset.bones[i].parent;
        }
        false
    };
    let inner = interior(asset, 96);
    (0..nb).into_par_iter().filter_map(|b| {
        let p = asset.bones[b].parent?;
        if count[b] < 12 { return None; }
        let mut a = sub(tails[b], heads[b]);
        if dot(a, a) < 1e-12 { a = sub(heads[b], heads[p]); }
        if dot(a, a) < 1e-12 { return None; }
        let a = norm(a);
        let reference = if dot(a, [0.0, 1.0, 0.0]).abs() < 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let mut bend = norm(cross(a, reference));
        let side = norm(cross(a, bend));
        let sym = |deg: [f64; 3], bend: V3| -> [(V3, f64); 6] {
            let r = deg.map(f64::to_radians);
            [(bend, r[0]), (bend, -r[0]), (side, r[1]), (side, -r[1]), (a, r[2]), (a, -r[2])]
        };
        let limb = limb_of[b].and_then(|(li, k)| rig.as_ref().map(|r| (&r.limbs[li], k)));
        // A limited inner joint bends from its lower to its upper limit about
        // the animator's own bend axis, the way the animator drives it.
        let limited = limb.and_then(|(l, k)| {
            if k == 0 || k + 1 >= l.joints.len() { return None; }
            let (low, high) = l.joint_limits.get(k - 1).copied().flatten()?;
            if l.joint_any.get(k - 1).copied().unwrap_or(false) { return None; }
            let r = gb_motion::anim::Animator::bend_references(&l.joints, l).get(k - 1).copied().flatten()?;
            let (inc, out) = (sub(l.joints[k], l.joints[k - 1]), sub(l.joints[k + 1], l.joints[k]));
            let mut rest = dot(norm(inc), norm(out)).clamp(-1.0, 1.0).acos();
            if dot(cross(inc, out), r) < 0.0 { rest = -rest; }
            Some((r, high.to_radians() - rest, low.to_radians() - rest))
        });
        let chain = limb.map_or(true, |(l, k)| k > 0 && matches!(l.role.as_str(), "tail" | "fin" | "wing" | "appendage"));
        let (poses, range) = match limited {
            Some((r, up, down)) => {
                bend = r;
                let side = norm(cross(a, bend));
                let h = HINGE_DEG.map(f64::to_radians);
                ([(bend, up), (bend, down), (side, h[0]), (side, -h[0]), (a, h[1]), (a, -h[1])], "limits")
            }
            None if !is_app(b) => (sym(TRUNK_DEG, bend), "trunk"),
            None if limb.is_some() && !chain => (sym(LIMB_DEG, bend), "limb"),
            None => (sym(CHAIN_DEG, bend), "chain"),
        };
        let mut moved = vec![false; nb];
        for i in 0..nb {
            let mut c = Some(i);
            while let Some(k) = c { if k == b { moved[i] = true; break; } c = asset.bones[k].parent; }
        }
        let wv: Vec<f32> = (0..asset.vertex_count()).map(|v| (0..4).filter(|&k| moved[asset.skin_index[4 * v + k] as usize]).map(|k| asset.skin_weight[4 * v + k]).sum()).collect();
        let blend: f64 = inner.verts.iter().map(|&v| { let w = wv[v] as f64; 4.0 * w * (1.0 - w) }).sum::<f64>() * inner.cell;
        // How far the joint sits from the pivot that keeps its volume.
        let wf: Vec<f64> = wv.iter().map(|&x| x as f64).collect();
        let pivot_offset = gb_rig::volume_pivot(&asset.positions, &asset.indices, &wf, heads[b], a).map_or([0.0; 3], |c| sub(heads[b], c));
        let zone_radius = {
            let (mut sw, mut r2) = (0.0, 0.0);
            for &v in inner.verts.iter() { let w = wv[v] as f64; sw += 4.0 * w * (1.0 - w); }
            for (k, &v) in inner.verts.iter().enumerate() { let w = wv[v] as f64; let d = sub(inner.points[k], heads[b]); let d = sub(d, scale(a, dot(d, a))); r2 += 4.0 * w * (1.0 - w) * dot(d, d); }
            if sw > 0.0 { (r2 / sw).sqrt() } else { 0.0 }
        };
        let moving = inner.verts.iter().filter(|&&v| wv[v] >= 0.5).count() as f64 * inner.cell;
        let part = moving.min(inner.verts.len() as f64 * inner.cell - moving);
        if part <= inner.cell || wv.iter().all(|&w| w <= 0.0 || w >= 1.0) { return None; }
        let moves_less = 2.0 * moving <= inner.verts.len() as f64 * inner.cell;
        let girdle = rig.as_ref().and_then(|r| r.limbs.iter().find(|l| l.bones.first() == Some(&b)).and_then(|l| l.girdle));
        Some(Joint { bone: b, parent: p, poses, range, blend, pivot_offset, zone_radius, part, moved: wv, bones: moved, moves_less, girdle })
    }).collect()
}

/// Key time of pose `i` (0..6) of joint `k`; time 0 is rest.
pub fn pose_time(k: usize, i: usize) -> f64 { (1 + 6 * k + i) as f64 }

/// The sweep as one clip: rest at 0, then each joint's six poses, one per second.
pub fn clip(asset: &Asset, joints: &[Joint]) -> Clip {
    let keys = 1 + 6 * joints.len();
    let times: Vec<f32> = (0..keys).map(|i| i as f32).collect();
    // Per bone, its rotation keys: each joint's poses, and a girdle's share
    // of its limb root's poses (the root takes the rest of the turn).
    let mut keyed: std::collections::BTreeMap<usize, Vec<[f32; 4]>> = Default::default();
    for (k, j) in joints.iter().enumerate() {
        let share = j.girdle.map_or(0.0, |g| g.1);
        for (i, &(axis, angle)) in j.poses.iter().enumerate() {
            let t = pose_time(k, i) as usize;
            keyed.entry(j.bone).or_insert_with(|| vec![[0f32, 0.0, 0.0, 1.0]; keys])[t] = quat_axis_angle(axis, angle * (1.0 - share)).map(|x| x as f32);
            if let Some((g, _)) = j.girdle {
                keyed.entry(g).or_insert_with(|| vec![[0f32, 0.0, 0.0, 1.0]; keys])[t] = quat_axis_angle(axis, angle * share).map(|x| x as f32);
            }
        }
    }
    let tracks = keyed.into_iter().map(|(bone, v)| Track { bone, channel: Channel::Rotation(v) }).collect();
    let _ = asset;
    Clip { name: "rom".into(), duration: (keys - 1) as f64, times, tracks, report: json!({"loop": false, "grounded": false}) }
}

/// Folds: of the surface this joint blends (triangles with a vertex weighted
/// partly to the moved bones), the share of area whose normal turned against
/// the rotation its weights call for (the joint's turn times the mean weight).
/// A seam that tears into a sawtooth or a skin that folds over itself.
fn folded(asset: &Asset, j: &Joint, pose: usize, posed: &[f32]) -> f64 {
    let (axis, angle) = j.poses[pose];
    let r = &asset.positions;
    let tri = |p: &[f32], t: &[u32]| { let at = |i: u32| { let i = 3 * i as usize; [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64] };
        let (a, b, c) = (at(t[0]), at(t[1]), at(t[2])); cross(sub(b, a), sub(c, a)) };
    let (sum, bad) = asset.indices.par_chunks_exact(3).map(|t| {
        let w: Vec<f32> = t.iter().map(|&i| j.moved[i as usize]).collect();
        if !w.iter().any(|&x| x > 0.02 && x < 0.98) { return (0.0, 0.0); }
        let n0 = tri(r, t);
        let area = len(n0);
        if area < 1e-18 { return (0.0, 0.0); }
        let mean = w.iter().sum::<f32>() as f64 / 3.0;
        let expect = quat_rotate(quat_axis_angle(axis, angle * mean), n0);
        (area, if dot(expect, tri(posed, t)) < 0.0 { area } else { 0.0 })
    }).reduce(|| (0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    if sum > 0.0 { bad / sum } else { 0.0 }
}

/// What the posed skin runs into, beyond the joint itself. Vertices on the
/// smaller side of the joint that move inside the surface are sorted by the
/// bone owning the surface they entered:
/// - `fold`: the other side of this joint near the joint (within 8% of the
///   height, at most three bones apart): the crease of the bend.
/// - `fused`: a bone they share skin with at rest (the rest pose fuses them).
/// - `collision`: a part they did not touch at rest (an ear swung into a horn,
///   a leg into the chest): the range reaches a neighbour. This is not skin
///   collapse; the volume measure counts overlapping parts in full.
/// Groups of 3+ vertices with a median depth of at least `res`, deepest first.
struct Contacts { owner: Vec<usize>, rest_inside: Vec<bool>, joined: std::collections::HashSet<(usize, usize)>, sk: crate::diag::Skeleton, height: f64, res: f64 }

impl Contacts {
    fn new(asset: &Asset) -> Self {
        let owner = crate::diag::dominant_bone(asset);
        let (lo, hi) = gb_rig::asset::bounds_of(&asset.positions);
        let height = (hi[1] - lo[1]).max(1e-9);
        let rest_inside = crate::diag::inside_set(&Bvh::new(&asset.positions, &asset.indices), &asset.positions, &asset.normals, height);
        let mut joined = std::collections::HashSet::new();
        let mut el = vec![];
        for (a, b) in crate::diag::edges(&asset.indices) {
            let (x, y) = (owner[a as usize], owner[b as usize]);
            if x != y { joined.insert((x.min(y), x.max(y))); }
            el.push(len(sub(vtx(&asset.positions, a as usize), vtx(&asset.positions, b as usize))));
        }
        // The mesh resolution: the median edge, about a clay voxel.
        el.sort_by(f64::total_cmp);
        let res = el.get(el.len() / 2).copied().unwrap_or(0.0);
        Contacts { owner, rest_inside, joined, sk: crate::diag::Skeleton::new(asset), height, res }
    }

    fn find(&self, asset: &Asset, j: &Joint, pos: &[f32], nrm: &[f32]) -> Vec<(&'static str, usize, usize, f64)> {
        let bvh = Bvh::new(pos, &asset.indices);
        let head = asset.bones[j.bone].rest;
        let reach = 0.08 * self.height;
        let side = |v: usize| (j.moved[v] >= 0.5) == j.moves_less;
        let hits: Vec<(usize, f64, usize)> = (0..pos.len() / 3).into_par_iter()
            .filter(|&v| side(v) && !self.rest_inside[v])
            .filter_map(|v| crate::diag::confirmed_depth(&bvh, pos, nrm, &self.owner, v, self.height).map(|(d, b)| (v, d, b)))
            .collect();
        let mut groups: std::collections::BTreeMap<(&'static str, usize), Vec<f64>> = Default::default();
        for (v, d, b) in hits {
            let a = self.owner[v];
            let near = len(sub(vtx(&asset.positions, v), head)) <= reach && self.sk.dist(a, b) <= 3;
            // The vertex is on the smaller side: moved if the joint moves less.
            let kind = if j.bones[b] == j.moves_less || near { "fold" }
                else if self.joined.contains(&(a.min(b), a.max(b))) { "fused" } else { "collision" };
            groups.entry((kind, b)).or_default().push(d);
        }
        groups.into_iter().filter_map(|((k, b), mut ds)| {
            ds.sort_by(f64::total_cmp);
            let m = ds[ds.len() / 2];
            (ds.len() >= 3 && m >= self.res).then_some((k, b, ds.len(), m))
        }).collect()
    }
}

fn vtx(p: &[f32], v: usize) -> V3 { [p[3 * v] as f64, p[3 * v + 1] as f64, p[3 * v + 2] as f64] }

/// Volume kept around each joint in each pose. `loss` is the share of the rest
/// volume lost (negative: the skin bulges). Sorted by the worst pose.
pub fn sweep(asset: &Asset, recipe: &gb_core::Recipe, appendages: &[String]) -> (Vec<Joint>, Clip, Value) {
    let js = joints(asset, recipe, appendages);
    let c = clip(asset, &js);
    let rest = mesh_volume(&asset.positions, &asset.indices);
    let open = open_edges(&asset.indices);
    let contacts = Contacts::new(asset);
    let rows: Vec<(f64, Value)> = js.par_iter().enumerate().map(|(k, j)| {
        let mut losses = serde_json::Map::new();
        let mut worst = (0.0f64, "");
        let mut folds = serde_json::Map::new();
        let mut fold_worst = (0.0f64, "rest");
        let mut met: Vec<Value> = vec![];
        for (i, pose) in POSES.iter().enumerate() {
            let (wm, wp) = pose_at(asset, Some(&c), pose_time(k, i));
            let (pos, nrm) = skin_vertices(asset, &wm, &wp);
            for (kind, b, n, d) in contacts.find(asset, j, &pos, &nrm) {
                if kind == "fold" { continue; }
                met.push(json!({"pose": pose, "time": pose_time(k, i), "kind": kind, "into": asset.bones[b].name, "vertices": n,
                    "depth": round_dp(d, 4), "depthOfHeight": round_dp(d / contacts.height, 4)}));
            }
            let loss = (rest - mesh_volume(&pos, &asset.indices)) / j.part;
            losses.insert(pose.to_string(), json!(round_dp(loss, 3)));
            let f = folded(asset, j, i, &pos);
            folds.insert(pose.to_string(), json!(round_dp(f, 3)));
            if f > fold_worst.0 { fold_worst = (f, pose); }
            if loss.abs() > worst.0.abs() || worst.1.is_empty() { worst = (loss, pose); }
        }
        met.sort_by(|x, y| y["depth"].as_f64().unwrap().total_cmp(&x["depth"].as_f64().unwrap()));
        // Preserve every contact until grading. Deep test poses can precede a limited bend.
        (worst.0, json!({"contacts": met, "bone": asset.bones[j.bone].name, "parent": asset.bones[j.parent].name,
            "range": j.range, "degrees": POSES.iter().zip(j.poses.iter()).map(|(p, x)| (p.to_string(), json!(round_dp(x.1.to_degrees(), 1)))).collect::<serde_json::Map<_, _>>(), "partVolume": round_dp(j.part / rest, 4), "pivotOffset": round_dp(len(j.pivot_offset) / j.zone_radius.max(1e-12), 3), "blendVolume": round_dp(j.blend / rest, 4), "loss": losses, "folded": folds, "worstFold": {"pose": fold_worst.1, "share": round_dp(fold_worst.0, 3)},
            "worst": {"pose": worst.1, "loss": round_dp(worst.0, 3), "time": pose_time(k, POSES.iter().position(|p| *p == worst.1).unwrap_or(0))}}))
    }).collect();
    let mut rows = rows;
    rows.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    let report = json!({"openEdges": open, "joints": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(),
        "note": "Each joint bent (bend+/-), side-bent (side+/-) and twisted (twist+/-) alone from rest; loss is the clay volume the whole mesh loses in that pose, as a share of the part the joint moves (partVolume, the smaller side of the joint, as a share of the whole; blendVolume is the clay its weights blend): rigid parts keep their volume, so the change is the skin's at that joint. Negative: it bulges. pivotOffset is the distance from the joint to the pivot that would keep its volume to first order, in radii of its blend zone (large: no pivot can; the skin it bends is lopsided). folded is the share of the joint's blended surface whose triangles flip against the turn: a torn seam or skin folding over itself. contacts lists what the moved skin runs into away from the joint's own crease: collision, a part it did not touch at rest (its range reaches a neighbour; not skin collapse, and not counted in loss), or fused, a part it shares skin with at rest. Some loss inside a deep bend is skin folding; a collapse that shows in `globberator rom` strips is a skinning or shape problem at that joint."});
    (js, c, report)
}

/// `globberator rom`: the sweep's report plus, for the named joints (or the
/// `top` worst), a strip of rest and the six poses from the joint's close-up.
pub fn render(src: crate::render::Source, recipe: &gb_core::Recipe, out: &std::path::Path, named: Option<Vec<String>>, top: usize) -> anyhow::Result<Value> {
    let crate::render::Source::Asset { asset, .. } = src else { anyhow::bail!("rom needs a recipe") };
    let (js, c, report) = sweep(&asset, recipe, &crate::diag::appendages(recipe, &asset));
    let names: Vec<String> = match named {
        Some(n) => {
            for b in &n { if !js.iter().any(|j| &asset.bones[j.bone].name == b) { anyhow::bail!("no swept joint {b}; joints: {:?}", js.iter().map(|j| asset.bones[j.bone].name.clone()).collect::<Vec<_>>()); } }
            n
        }
        None => report["joints"].as_array().unwrap().iter().take(top).map(|j| j["bone"].as_str().unwrap().to_string()).collect(),
    };
    std::fs::create_dir_all(out)?;
    let strips = strips(asset, &js, c, &report, &names, out)?;
    std::fs::write(out.join("rom.json"), crate::jsfmt::pretty(&report) + "\n")?;
    Ok(json!({"strips": strips, "report": out.join("rom.json").display().to_string(), "flags": crate::gates::rom_flags(&report), "joints": report["joints"]}))
}

/// One strip per named joint: rest, then its six poses, labelled with the
/// angle, volume change and folded share, written as `rom_BONE.png`.
pub fn strips(asset: Asset, js: &[Joint], c: Clip, report: &Value, names: &[String], out: &std::path::Path) -> anyhow::Result<Vec<String>> {
    use crate::render::{joint_camera, render_at, RenderArgs, Source};
    std::fs::create_dir_all(out)?;
    let index: Vec<(String, usize)> = js.iter().enumerate().map(|(k, j)| (asset.bones[j.bone].name.clone(), k)).collect();
    let src = Source::Asset { asset, clips: vec![c] };
    let ra = RenderArgs { width: 600, height: 500, ..Default::default() };
    let rows: Vec<&Value> = report["joints"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let strips: Vec<anyhow::Result<String>> = names.par_iter().map(|b| {
        let k = index.iter().find(|(n, _)| n == b).ok_or_else(|| anyhow::anyhow!("no swept joint {b}"))?.1;
        let row = rows.iter().find(|r| r["bone"] == b.as_str()).ok_or_else(|| anyhow::anyhow!("no report for {b}"))?;
        let Source::Asset { asset, .. } = &src else { unreachable!() };
        let cam = joint_camera(asset, b)?;
        let mut tiles = vec![("rest".to_string(), render_at(&src, &cam, Some("rom"), 0.0, &ra)?)];
        for (i, p) in POSES.iter().enumerate() {
            let img = render_at(&src, &cam, Some("rom"), pose_time(k, i), &ra)?;
            tiles.push((format!("{p} {:+.0}° vol {:+.0}% fold {:.0}%", row["degrees"][p].as_f64().unwrap_or(0.0), -row["loss"][p].as_f64().unwrap_or(0.0) * 100.0, row["folded"][p].as_f64().unwrap_or(0.0) * 100.0), img));
        }
        let sheet = gb_render::contact_sheet(&tiles, 7, Some(&format!("{b}: bend, side, twist")));
        let f = out.join(format!("rom_{b}.png"));
        sheet.save(&f)?;
        Ok(f.display().to_string())
    }).collect();
    strips.into_iter().collect()
}
