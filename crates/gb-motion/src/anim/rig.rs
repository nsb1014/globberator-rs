//! The animator's view of a creature (the Python builder's `rig` dict),
//! derived from an assembled Rust asset and its recipe.
use super::m3::*;
use anyhow::{anyhow, Result};
use gb_core::{json as j, math::*};
use gb_rig::{asset::tip_bones, Asset, TipContacts};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Jaw { pub bone: usize, pub axis: V3, pub angle: f64, pub role: String }

#[derive(Clone, Debug, Default)]
pub struct Contacts { pub heel: V3, pub sole: V3, pub toe: V3 }

#[derive(Clone, Debug)]
pub struct LimbInfo {
    pub uid: String,
    pub key: String,
    /// leg, arm, tail, wing, fin or appendage.
    pub role: String,
    pub joints: Vec<V3>,
    pub bones: Vec<usize>,
    pub side: f64,
    pub u: f64,
    pub sole_local: V3,
    pub parent_bone: usize,
    pub radii: Vec<f64>,
    pub contacts: Option<Contacts>,
    pub stance: Option<String>,
    /// Signed [min, max] bend in degrees per inner joint (None = no limit).
    pub joint_limits: Vec<Option<(f64, f64)>>,
    pub joint_any: Vec<bool>,
    pub joint_axes: Vec<Option<V3>>,
    pub states: HashMap<String, Vec<Option<f64>>>,
    pub has_states: bool,
    pub root_range: Option<(f64, f64)>,
    pub tip_frame: M3,
    pub tip_hinge_frame: M3,
    pub jaws: Vec<Jaw>,
    pub pad_roll_surface: Option<Vec<V3>>,
    pub knuckle_local: Option<V3>,
    pub family: Option<String>,
    pub has_foot: bool,
    pub socket: bool,
    pub hand_width: Option<f64>,
    pub hand_reach: f64,
    pub walk_sole_z: Option<f64>,
    pub motion_cap: Option<String>,
    pub membrane_guides: bool,
    pub finger_guides: bool,
    pub joint_support: Vec<usize>,
    pub length: f64,
    /// The spine bone the limb hangs from (through its girdle, if any).
    pub spine_bone: usize,
    /// The limb's girdle bone and the share of the limb's swing it follows.
    pub girdle: Option<(usize, f64)>,
}

#[derive(Clone, Debug)]
pub struct PartInfo {
    pub uid: String,
    pub part: String,
    pub cap: String,
    pub bone: usize,
    pub parent: usize,
    pub frame: M3,
    pub frame_inv: M3,
    pub mirrored: bool,
    pub jaws: Vec<Jaw>,
    pub u: f64,
    pub span: Option<V3>,
    pub stows: Vec<String>,
}

/// Authored gait style (recipe motion.style, or a custom clip's style):
/// multipliers on the planned gait and phase offsets per limb.
#[derive(Clone, Debug)]
pub struct Style {
    pub stride: f64, pub lift: f64, pub frequency: f64, pub bob: f64, pub settle: f64,
    pub duty_walk: Option<f64>, pub duty_run: Option<f64>,
    pub head_sweep: f64, pub tail_wag: f64, pub stand_settle: Option<f64>,
    /// Phase offsets by limb key (fore_L) or uid (both sides): (walk, run).
    pub offsets: HashMap<String, (Option<f64>, Option<f64>)>,
}
impl Default for Style {
    fn default() -> Self { Style { stride: 1.0, lift: 1.0, frequency: 1.0, bob: 1.0, settle: 0.0, head_sweep: 1.0, tail_wag: 1.0, stand_settle: None, duty_walk: None, duty_run: None, offsets: HashMap::new() } }
}
impl Style {
    /// Overlay a JSON style ({stride, lift, frequency, bob, settle, duty: {walk, run}, offsets: {limb: phase | {walk, run}}}).
    pub fn with(mut self, v: &Value) -> Style {
        if !v.is_object() { return self; }
        self.stride = j::f(v, "stride", self.stride);
        self.lift = j::f(v, "lift", self.lift);
        self.frequency = j::f(v, "frequency", self.frequency);
        self.bob = j::f(v, "bob", self.bob);
        self.settle = j::f(v, "settle", self.settle);
        self.head_sweep = j::f(v, "headSweep", self.head_sweep).max(0.0);
        self.tail_wag = j::f(v, "tailWag", self.tail_wag).max(0.0);
        if let Some(s) = j::fo(v, "standSettle") { self.stand_settle = Some(s.max(0.0)); }
        if let Some(d) = v.get("duty") {
            if let Some(x) = d.as_f64() { self.duty_walk = Some(x); self.duty_run = Some(x); }
            if let Some(x) = j::fo(d, "walk") { self.duty_walk = Some(x); }
            if let Some(x) = j::fo(d, "run") { self.duty_run = Some(x); }
        }
        if let Some(o) = v.get("offsets").and_then(Value::as_object) {
            for (k, x) in o {
                let e = if let Some(p) = x.as_f64() { (Some(p), Some(p)) } else { (j::fo(x, "walk"), j::fo(x, "run")) };
                self.offsets.insert(k.clone(), e);
            }
        }
        self
    }
}

#[derive(Clone, Debug)]
pub struct AnimRig {
    pub style: Style,
    pub rest: Vec<V3>,
    /// Animator hierarchy: the spine radiates from the hub (-1 = none).
    pub parents: Vec<isize>,
    pub names: Vec<String>,
    pub spine: Vec<usize>,
    pub hub: usize,
    pub parts: Vec<PartInfo>,
    pub limbs: Vec<LimbInfo>,
    pub leg_len: f64,
    pub body_len: f64,
    pub body_h: f64,
    pub body_w: f64,
    pub spine_radii: Vec<(f64, f64)>,
    pub locomotion: Option<String>,
    pub gait_humanoid: bool,
    pub metaball: bool,
    pub bell_center: Option<V3>,
    pub bell_rim: Option<usize>,
}

/// Map a recipe limb role onto the animator's roles.
pub fn anim_role(role: &str) -> &'static str {
    let r = role.to_ascii_lowercase();
    if r.contains("leg") { "leg" }
    else if r.contains("arm") || r == "hand" { "arm" }
    else if r.contains("wing") { "wing" }
    else if r.contains("fin") || r.contains("flipper") || r == "paddle" { "fin" }
    else if r.contains("tail") { "tail" }
    else { "appendage" }
}

fn tip_stance(tip: &str) -> Option<&'static str> {
    match tip {
        "paw_digitigrade" | "bird_foot" | "pad" => Some("digitigrade"),
        "hoof" => Some("unguligrade"),
        "foot" => Some("plantigrade"),
        "claw" => Some("point"),
        _ => None,
    }
}

fn limit_pair(v: &Value) -> Option<(f64, f64)> {
    let a = v.as_array()?;
    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
}

/// Motion data from a library part spec (library/parts/ID.json), if present.
fn library_motion(id: &str) -> Value {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library/parts").join(format!("{id}.json"));
    std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v["motion"].clone()).unwrap_or(Value::Null)
}

/// Resample a per-joint list to `count` joints (the Python _per_joint).
fn per_joint<T: Clone>(values: &[T], count: usize) -> Vec<T> {
    if values.len() == count || values.is_empty() { return values.to_vec(); }
    (0..count).map(|k| values[((k as f64) * (values.len() - 1) as f64 / (count.max(2) - 1) as f64).round() as usize].clone()).collect()
}

impl AnimRig {
    pub fn from_asset(asset: &Asset, recipe: &gb_core::Recipe) -> Result<AnimRig> {
        let bi = |n: &str| asset.bone_index.get(n).copied().ok_or_else(|| anyhow!("missing bone {n}"));
        let rest: Vec<V3> = asset.bones.iter().map(|b| b.rest).collect();
        let names: Vec<String> = asset.bones.iter().map(|b| b.name.clone()).collect();
        let lay = &asset.layout;
        let spine_names = &lay.trunk.names;
        let spine: Vec<usize> = spine_names.iter().map(|n| bi(n)).collect::<Result<_>>()?;
        let sp = &lay.spine;
        let ground = asset.ground;
        let station_of = |name: &str| -> usize {
            let st = j::arr(recipe.get("rig"), "spine").iter().find(|s| j::s(s, "name") == Some(name)).and_then(|s| j::s(s, "station")).unwrap_or("");
            sp.station(st).unwrap_or(0)
        };
        let spine_radii: Vec<(f64, f64)> = spine_names.iter().map(|n| { let s = &sp.stations[station_of(n)]; (s.w, s.h) }).collect();
        let body_len = sp.length();
        let body_w = sp.stations.iter().map(|s| s.w).fold(0.0, f64::max);

        let motion = recipe.get("motion");
        let mut limbs = vec![];
        for (key, e) in &lay.limbs {
            let limb = recipe.limbs().iter().find(|l| j::s(l, "uid") == Some(e.uid.as_str())).cloned().unwrap_or(Value::Null);
            let role = match j::s(&limb, "motion") { Some(m @ ("tail" | "fin" | "wing")) => m.to_string(), _ => anim_role(&e.role).to_string() };
            let bones: Vec<usize> = e.bones.iter().map(|n| bi(n)).collect::<Result<_>>()?;
            let joints: Vec<V3> = bones.iter().map(|&b| rest[b]).collect();
            let lengths: Vec<f64> = joints.windows(2).map(|w| len(sub(w[1], w[0]))).collect();
            let length: f64 = lengths.iter().sum();
            let radii = j::nums(limb.get("radii").unwrap_or(&Value::Null)).iter().map(|r| r * j::fo(&limb, "scale").unwrap_or(1.0)).collect::<Vec<_>>();
            let end = *joints.last().unwrap();
            let side = if e.suffix.is_empty() { if joints[0][0] > 1e-5 { 1.0 } else if joints[0][0] < -1e-5 { -1.0 } else { 0.0 } } else { e.side };
            let u = sp.project([0.0, joints[0][1] - ground, joints[0][2]]) / body_len.max(1e-9);
            let tip = limb.get("tip").and_then(|t| j::s(t, "part")).unwrap_or("");
            let find = |c: &str| asset.contacts.iter().find(|(k, _)| *k == format!("{key}.{c}")).map(|(_, p)| *p);
            let contacts = match (find("heel"), find("toe")) {
                (Some(h), Some(t)) => {
                    let sole = find("sole").unwrap_or([(h[0] + t[0]) / 2.0, h[1].min(t[1]), (h[2] + t[2]) / 2.0]);
                    Some(Contacts { heel: sub(h, end), sole: sub(sole, end), toe: sub(t, end) })
                }
                _ => None,
            };
            let rlast = radii.last().copied().unwrap_or(0.03);
            let sole_local = contacts.as_ref().map(|c| c.sole).unwrap_or([0.0, -rlast, 0.0]);
            let inner = joints.len().saturating_sub(2);
            // Joint limits: the recipe's bendLimits, else a library family's motion data.
            let fam = j::s(&limb, "family").map(str::to_string);
            let fm = fam.as_deref().map(library_motion).unwrap_or(Value::Null);
            let fam_joints = j::arr(&fm, "joints");
            let mut joint_limits: Vec<Option<(f64, f64)>> = per_joint(&fam_joints.iter().map(|jt| limit_pair(&jt["bend_deg"])).collect::<Vec<_>>(), inner);
            let mut joint_any: Vec<bool> = per_joint(&fam_joints.iter().map(|jt| matches!(j::s(jt, "type"), Some("ball" | "hydrostatic"))).collect::<Vec<_>>(), inner);
            if let Some(given) = limb.get("bendLimits").and_then(Value::as_array) {
                for (k, g) in given.iter().enumerate() {
                    if let Some(p) = limit_pair(g) {
                        while joint_limits.len() <= k { joint_limits.push(None); }
                        joint_limits[k] = Some(p);
                        while joint_any.len() <= k { joint_any.push(false); }
                        joint_any[k] = false;
                    }
                }
            }
            joint_any.resize(joint_limits.len(), false);
            let joint_axes: Vec<Option<V3>> = per_joint(&fam_joints.iter().map(|jt| j::v3k(jt, "axis")).collect::<Vec<_>>(), inner)
                .into_iter().map(|a| a.map(|v| if side < 0.0 { [v[0], -v[1], -v[2]] } else { v })).collect();
            let mut states = HashMap::new();
            let has_states = fm.get("states").map_or(false, |s| s.is_object());
            if let Some(so) = fm.get("states").and_then(Value::as_object) {
                for name in so.keys() {
                    let mut state = so[name].clone();
                    let mut seen = vec![name.clone()];
                    while let Some(s) = state.as_str() {
                        if s == "rest" || seen.iter().any(|x| x == s) { break; }
                        seen.push(s.to_string());
                        state = so.get(s).cloned().unwrap_or(Value::String("rest".into()));
                    }
                    let bends: Vec<Option<f64>> = match state.get("bend").and_then(Value::as_array) {
                        Some(b) => per_joint(&b.iter().map(Value::as_f64).collect::<Vec<_>>(), inner),
                        None => vec![None; inner],
                    };
                    states.insert(name.clone(), bends);
                }
            }
            let root_range = fm.get("root").and_then(|r| limit_pair(&r["range_deg"]));
            let tip_motion = if role == "leg" && !tip.is_empty() { library_motion(tip) } else { Value::Null };
            let stance = j::s(&limb, "stance").map(str::to_string)
                .or_else(|| tip_stance(tip).map(str::to_string))
                .or_else(|| j::s(&tip_motion, "stance").map(str::to_string))
                .or_else(|| j::s(&fm, "stance").map(str::to_string));
            let mirror = side < 0.0;
            let tip_frame = if mirror { M3::diag(-1.0, 1.0, 1.0) } else { I3 };
            let (tip_hinge_frame, jaws) = e.tip_anim.as_ref().map(|a| part_motion(asset, a)).unwrap_or((I3, vec![]));
            // Use the same source as the support sampler. For newly enabled
            // hinged hands, measure their actual reach, not the wrist tube.
            let sampled_bones = if e.tip_contacts == TipContacts::TipMesh || !jaws.is_empty() {
                tip_bones(e, &asset.bones, &asset.bone_index)
            } else { vec![*bones.last().unwrap()] };
            let tip_points: Vec<V3> = (0..asset.vertex_count()).filter(|&v| {
                let (mut best, mut w) = (usize::MAX, 0f32);
                for k in 0..4 { if asset.skin_weight[4 * v + k] > w { w = asset.skin_weight[4 * v + k]; best = asset.skin_index[4 * v + k] as usize; } }
                sampled_bones.contains(&best) && w > 0.5
            }).map(|v| sub([asset.positions[3 * v] as f64, asset.positions[3 * v + 1] as f64, asset.positions[3 * v + 2] as f64], end)).collect();
            let pad_roll_surface = if e.tip_contacts != TipContacts::Anatomical && stance.as_deref() == Some("digitigrade") && !tip_points.is_empty() && role == "leg" {
                let mut support = std::collections::BTreeSet::new();
                for a in (-24..=24).step_by(2) {
                    let up = rot(RIGHTV, (a as f64).to_radians()).col(1);
                    let i = tip_points.iter().enumerate().min_by(|x, y| dot(*x.1, up).partial_cmp(&dot(*y.1, up)).unwrap()).map(|x| x.0).unwrap();
                    support.insert(i);
                }
                Some(support.into_iter().map(|i| tip_points[i]).collect())
            } else { None };
            let walk_sole_z = if e.tip_contacts != TipContacts::TerminalMesh { Some(sole_local[2]) } else if role == "leg" && !tip.is_empty() && !tip_points.is_empty() {
                let low = tip_points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                let band: Vec<&V3> = tip_points.iter().filter(|p| p[1] <= low + 0.002 * length).collect();
                Some(band.iter().map(|p| p[2]).sum::<f64>() / band.len() as f64)
            } else { None };
            let (hand_width, hand_reach) = if role == "arm" && !tip.is_empty() && !tip_points.is_empty() {
                (Some(tip_points.iter().map(|p| hypot2(p[0], p[1])).fold(0.0, f64::max)), tip_points.iter().map(|p| len(*p)).fold(0.0, f64::max))
            } else { (None, 0.0) };
            let parent_bone = bi(&e.parent_bone)?;
            let girdle = gb_parts::limb::is_girdle(&e.parent_bone).then(|| (parent_bone, j::f(&limb, "girdleFollow", 0.3)));
            let mut spine_bone = parent_bone;
            while !spine.contains(&spine_bone) { match asset.bones[spine_bone].parent { Some(p) => spine_bone = p, None => break } }
            limbs.push(LimbInfo {
                uid: e.uid.clone(), key: key.clone(), role: role.clone(), joints, bones, side, u, sole_local,
                parent_bone, spine_bone, girdle, radii, contacts, stance, joint_limits, joint_any, joint_axes, states, has_states, root_range,
                tip_frame, tip_hinge_frame, jaws, pad_roll_surface, knuckle_local: None, family: fam, has_foot: role == "leg", socket: true,
                hand_width, hand_reach, walk_sole_z, motion_cap: j::s(&limb, "motionCap").map(str::to_string),
                membrane_guides: false, finger_guides: false, joint_support: vec![], length,
            });
        }
        let legs: Vec<&LimbInfo> = limbs.iter().filter(|l| l.role == "leg").collect();
        let n = spine.len();
        let hub = if legs.is_empty() { n / 2 } else {
            let avg = legs.iter().map(|l| spine.iter().position(|&b| b == l.spine_bone).unwrap_or(0) as f64).sum::<f64>() / legs.len() as f64;
            (avg.round() as usize).min(n - 1)
        };
        let leg_len = if legs.is_empty() { 0.0 } else { legs.iter().map(|l| l.length).sum::<f64>() / legs.len() as f64 };
        let mut parents: Vec<isize> = asset.bones.iter().map(|b| b.parent.map(|p| p as isize).unwrap_or(-1)).collect();
        parents[spine[hub]] = 0;
        for i in hub + 1..n { parents[spine[i]] = spine[i - 1] as isize; }
        for i in (0..hub).rev() { parents[spine[i]] = spine[i + 1] as isize; }

        // Parts with their own bone (chained prims) animate by capability.
        let mut parts = vec![];
        for part in recipe.parts() {
            if j::s(part, "part") != Some("prims") { continue; }
            let params = j::obj(part, "params");
            let nchain = j::rows(params.get("chain").unwrap_or(&Value::Null)).len();
            if nchain < 2 { continue; }
            let uid = j::s(part, "uid").unwrap_or("");
            let cap = j::s(&params, "cap").unwrap_or("").to_string();
            for (suffix, mirrored) in [("", false), ("_L", false), ("_R", true)] {
                let Some(&bone) = asset.bone_index.get(&format!("{uid}{suffix}")) else { continue };
                let parent = asset.bones[bone].parent.unwrap_or(0);
                let p = rest[bone];
                let frame = I3;
                parts.push(PartInfo {
                    uid: uid.into(), part: "prims".into(), cap: cap.clone(), bone, parent, frame, frame_inv: frame.inv(), mirrored,
                    jaws: vec![], u: sp.project([0.0, p[1] - ground, p[2]]) / body_len.max(1e-9), span: None, stows: vec![],
                });
            }
        }
        // Library parts: their own bone, part frame, capability and hinged pieces.
        for e in &lay.parts {
            let Some(a) = &e.anim else { continue };
            let Some(&bone) = asset.bone_index.get(&e.bone) else { continue };
            let (frame, jaws) = part_motion(asset, a);
            let p = rest[bone];
            parts.push(PartInfo {
                uid: e.uid.clone(), part: j::s(a, "part").unwrap_or("").into(), cap: j::s(a, "cap").unwrap_or("").into(), bone,
                parent: asset.bones[bone].parent.unwrap_or(0), frame, frame_inv: frame.inv(), mirrored: a["mirrored"].as_bool() == Some(true),
                jaws, u: sp.project([0.0, p[1] - ground, p[2]]) / body_len.max(1e-9), span: None, stows: vec![],
            });
        }
        let loco = j::s(motion, "locomotion").or_else(|| j::s(&recipe.0, "locomotion")).map(str::to_string);
        let bell = loco.as_deref() == Some("pulse") || motion.get("bell").is_some();
        Ok(AnimRig {
            style: Style::default().with(motion.get("style").unwrap_or(&Value::Null)),
            rest, parents, names, hub, parts, leg_len, body_len, body_w,
            body_h: spine_radii.get(hub).map(|r| r.1).unwrap_or(0.1),
            spine_radii, spine,
            locomotion: if bell { None } else { loco },
            gait_humanoid: j::s(&recipe.0, "gait") == Some("humanoid") || j::s(motion, "gait") == Some("humanoid"),
            metaball: false,
            bell_center: if bell { Some([0.0, 0.0, 0.0]).map(|_: V3| rest_hub(asset, &lay.trunk.names, hub)) } else { None },
            limbs,
            bell_rim: None,
        })
    }
}

fn part_motion(asset: &Asset, a: &Value) -> (M3, Vec<Jaw>) {
    let cols: Vec<V3> = a["frame"].as_array().map(|c| c.iter().filter_map(j::v3).collect()).unwrap_or_default();
    let frame = if cols.len() == 3 { M3::from_cols(cols[0], cols[1], cols[2]) } else { I3 };
    let jaws = a["hinges"].as_array().into_iter().flatten().filter_map(|h| {
        let bone = *asset.bone_index.get(j::s(h, "bone")?)?;
        Some(Jaw { bone, axis: j::v3k(h, "axis").unwrap_or(RIGHTV), angle: j::f(h, "angle", 0.0), role: j::s(h, "role").unwrap_or("jaw").to_string() })
    }).collect();
    (frame, jaws)
}

fn rest_hub(asset: &Asset, names: &[String], hub: usize) -> V3 {
    asset.bone_index.get(&names[hub]).map(|&b| asset.bones[b].rest).unwrap_or([0.0; 3])
}

impl AnimRig {
    /// The rig in the Python animator's dict schema (for parity checks).
    pub fn to_python(&self) -> Value {
        use serde_json::json;
        let m = |x: &M3| json!(x.0);
        let limbs: Vec<Value> = self.limbs.iter().map(|l| {
            let mut v = json!({
                "uid": l.uid, "name": l.key, "role": l.role, "joints": l.joints, "bones": l.bones, "side": l.side, "u": l.u,
                "sole_local": l.sole_local, "parent_bone": l.parent_bone, "radii": l.radii, "length": l.length,
                "joint_limits": l.joint_limits.iter().map(|x| x.map(|(a, b)| json!([a, b])).unwrap_or(Value::Null)).collect::<Vec<_>>(),
                "joint_any": l.joint_any, "tip_frame": m(if l.jaws.is_empty() { &l.tip_frame } else { &l.tip_hinge_frame }),
                "jaws": l.jaws.iter().map(|h| json!({"bone": h.bone, "axis": h.axis, "angle": h.angle, "role": h.role})).collect::<Vec<_>>(), "has_foot": l.has_foot,
                "socket": {"kind": "foot", "frame": m(&l.tip_frame)},
            });
            if l.joint_axes.iter().any(|a| a.is_some()) { v["joint_axes"] = json!(l.joint_axes); }
            if let Some(c) = &l.contacts { v["contacts"] = json!({"heel": c.heel, "sole": c.sole, "toe": c.toe}); }
            if let Some(s) = &l.stance { v["stance"] = json!(s); }
            if let Some(p) = &l.pad_roll_surface { v["pad_roll_surface"] = json!(p); }
            if let Some(f) = &l.family { v["family"] = json!(f); }
            if let Some(w) = l.hand_width { v["hand_width"] = json!(w); }
            if l.hand_reach > 0.0 { v["hand_reach"] = json!(l.hand_reach); }
            if let Some(r) = l.root_range { v["root_range"] = json!([r.0, r.1]); }
            if let Some(w) = l.walk_sole_z { v["walk_sole_z"] = json!(w); }
            if l.has_states { v["states"] = json!(l.states); }
            if let Some(mc) = &l.motion_cap { v["motion_cap"] = json!(mc); }
            v
        }).collect();
        let parts: Vec<Value> = self.parts.iter().map(|p| json!({"uid": p.uid, "part": p.part, "cap": p.cap, "bone": p.bone, "parent": p.parent,
            "frame": m(&p.frame), "mirrored": p.mirrored, "u": p.u,
            "jaws": p.jaws.iter().map(|jw| json!({"bone": jw.bone, "axis": jw.axis, "angle": jw.angle, "role": jw.role})).collect::<Vec<_>>()})).collect();
        let mut v = json!({"rest": self.rest, "parents": self.parents, "names": self.names, "spine": self.spine, "hub": self.hub,
            "parts": parts, "limbs": limbs, "leg_len": self.leg_len, "body_len": self.body_len, "body_h": self.body_h, "body_w": self.body_w,
            "spine_radii": self.spine_radii.iter().map(|r| json!([r.0, r.1])).collect::<Vec<_>>()});
        if let Some(l) = &self.locomotion { v["locomotion"] = json!(l); }
        if self.gait_humanoid { v["gait"] = json!("humanoid"); }
        if let Some(c) = self.bell_center { v["bell_center"] = json!(c); }
        v
    }
}
