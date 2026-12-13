//! Procedural motion for four-legged creatures: gaits (walk, trot, gallop), a
//! breathing idle and a planted-feet sniff. Each clip is posed frame by frame
//! (body, foot IK, tail, ears) and baked to local-rotation keyframes.
//! Locomotion is in place; stance feet slide back at the reported speed.
use crate::clip::{Channel, Clip, Track};
use crate::dynamics::{Chain, DynParams};
use crate::pose::{align_quat, two_bone, Ik, Poser};
use anyhow::{anyhow, bail, Result};
use gb_clay::Shape;
use gb_core::{json as j, math::*};
use gb_rig::Asset;
use serde_json::{json, Map, Value};
use std::f64::consts::{PI, TAU};

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];

pub fn default_specs() -> Map<String, Value> {
    let v = json!({
        "idle": {"type": "idle", "duration": 4, "breath": {"period": 2, "pitch": 0.8, "lift": 0.003}, "sway": 0.008,
                 "look": {"yaw": 9, "pitch": 3}, "tail": {"wag": 4, "rate": 1}},
        "walk": {"type": "gait", "period": 0.6, "duty": 0.62, "stride": 0.5, "lift": 0.065,
                 "offsets": {"hind_L": 0, "fore_L": 0.25, "hind_R": 0.5, "fore_R": 0.75},
                 "bob": {"amp": 0.007, "harmonic": 2, "phase": 0.1}, "roll": 1.2, "yaw": 2.5,
                 "headNod": {"amp": 2, "harmonic": 2, "phase": 0.2}, "tail": {"wag": 7, "harmonic": 1},
                 "legs": {"foreleg": {"pastern": 85, "curl": 100, "lift": 0.1, "center": 0.05}, "hindleg": {"pastern": 30, "curl": 30, "center": 0.15}}},
        "trot": {"type": "gait", "period": 0.4, "duty": 0.45, "stride": 0.36, "lift": 0.08,
                 "offsets": {"hind_L": 0, "fore_R": 0, "hind_R": 0.5, "fore_L": 0.5},
                 "bob": {"amp": 0.012, "harmonic": 2, "phase": 0.05}, "roll": 0.6, "yaw": 1.5,
                 "headNod": {"amp": 1.5, "harmonic": 2, "phase": 0.1}, "tail": {"wag": 6, "harmonic": 1},
                 "legs": {"foreleg": {"pasternFollow": 1, "pasternBias": 12, "pastern": 22, "curl": 68, "lift": 0.082, "center": -0.045},
                          "hindleg": {"pasternFollow": 1.45, "pasternBias": -27, "curl": 30, "lift": 0.085, "center": 0.09}}},
        "run": {"type": "gait", "period": 0.3, "duty": 0.28, "stride": 0.46, "lift": 0.1,
                "offsets": {"hind_L": 0, "hind_R": 0.1, "fore_L": 0.5, "fore_R": 0.6},
                "bob": {"amp": 0.02, "harmonic": 1, "phase": 0.25}, "pitch": {"amp": 4, "phase": 0.3},
                "flex": {"amp": 9, "phase": 0.72}, "headNod": {"amp": 3, "harmonic": 1, "phase": 0.55},
                "tail": {"wag": 3, "harmonic": 1, "lift": -12},
                "legs": {"foreleg": {"pastern": 105, "curl": 120, "lift": 0.14, "center": 0.03}, "hindleg": {"pastern": 45, "curl": 40, "center": 0.18}}},
        "sniff": {"type": "sniff", "duration": 3.6, "dips": [[0.06, 0.46], [0.54, 0.94]], "noseHeight": 0.06, "lower": 0.05,
                  "trunkPitch": 10, "chestPitch": 12, "headPitch": 70, "maxNeck": 60, "sniffRate": 5, "sniffAmp": 2.5,
                  "tail": {"wag": 10, "rate": 2}}
    });
    v.as_object().unwrap().clone()
}

fn frac(x: f64) -> f64 { x - x.floor() }
fn cycles(rate: f64, duration: f64) -> f64 { (rate * duration).round().max(1.0) }
fn sub_f(v: &Value, a: &str, b: &str, d: f64) -> f64 { v.get(a).map_or(d, |o| j::f(o, b, d)) }

pub struct Leg {
    pub key: String, pub role: String, pub parent: usize,
    // The two IK links end at the paw or at a separately posed pastern.
    pub upper: usize, pub lower: usize, pub paw: usize,
    pub pastern: Option<(usize, V3)>,
    pub pad_offset: V3,
    pub r: [V3; 2], pub lengths: [f64; 2],
    pub pole: V3, pub rest_normal: V3, pub contacts: Vec<V3>,
}
pub struct Ear { pub root: usize, pub tip: usize, pub side: f64 }

pub struct Rig {
    pub poser: Poser,
    pub legs: Vec<Leg>,
    pub tail: Vec<usize>,
    pub ears: Vec<Ear>,
    pub nose: Option<V3>,
    pub pelvis: usize,
    pub head: usize,
    pub trunk: Vec<usize>,
    pub neck: Vec<usize>,
    /// Spring follow-through chains (tail, appendages).
    pub chains: Vec<Chain>,
}

/// Spring follow-through chains: tails by default, and any limb or chained
/// prims part with a `dynamics` object (`dynamics: false` turns one off).
pub fn dynamic_chains(asset: &Asset, recipe: &gb_core::Recipe, poser: &Poser) -> Result<Vec<Chain>> {
    let bi = |n: &str| asset.bone_index.get(n).copied().ok_or_else(|| anyhow!("missing bone {n}"));
    let motion_dyn = recipe.get("motion").get("dynamics").cloned().unwrap_or(Value::Null);
    let chain_of = |name: &str, names: &[String], params: DynParams| -> Result<Chain> {
        let idx: Vec<usize> = names.iter().map(|n| bi(n)).collect::<Result<_>>()?;
        let ends = idx.windows(2).map(|w| poser.rest_local[w[1]]).collect();
        Ok(Chain { name: name.into(), bones: idx[..idx.len() - 1].to_vec(), ends, params })
    };
    let mut chains = vec![];
    for (key, e) in &asset.layout.limbs {
        let limb = recipe.limbs().iter().find(|l| j::s(l, "uid") == Some(e.uid.as_str())).cloned().unwrap_or(Value::Null);
        let dynv = limb.get("dynamics").cloned().unwrap_or(Value::Null);
        if e.bones.len() < 2 { continue; }
        if e.role == "tail" {
            let base = DynParams::from(DynParams::tail(), motion_dyn.get("tail").unwrap_or(&Value::Null));
            if dynv != Value::Bool(false) { chains.push(chain_of(key, &e.bones, DynParams::from(base, &dynv))?); }
        } else if dynv.is_object() {
            chains.push(chain_of(key, &e.bones, DynParams::from(DynParams::appendage(), &dynv))?);
        }
    }
    for part in recipe.parts() {
        if j::s(part, "part") != Some("prims") { continue; }
        let params = j::obj(part, "params");
        let Some(dynv) = params.get("dynamics").filter(|d| d.is_object()) else { continue };
        let n = j::rows(params.get("chain").unwrap_or(&Value::Null)).len();
        if n < 2 { continue; }
        let uid = j::s(part, "uid").unwrap_or("");
        let base = DynParams::from(DynParams::appendage(), motion_dyn.get("appendage").unwrap_or(&Value::Null));
        for suffix in ["", "_L", "_R"] {
            let names = gb_parts::prims::chain_bone_names(uid, suffix, n);
            if names.iter().all(|nm| asset.bone_index.contains_key(nm)) {
                chains.push(chain_of(&format!("{uid}{suffix}"), &names, DynParams::from(base.clone(), dynv))?);
            }
        }
    }
    Ok(chains)
}

pub fn describe_rig(asset: &Asset, recipe: &gb_core::Recipe) -> Result<Rig> {
    let poser = Poser::new(asset);
    let bi = |n: &str| asset.bone_index.get(n).copied().ok_or_else(|| anyhow!("missing bone {n}"));
    let spine_names: Vec<String> = j::arr(recipe.get("rig"), "spine").iter().map(|s| j::s(s, "name").unwrap_or("").to_string()).collect();
    let spine_names = if spine_names.is_empty() { asset.layout.trunk.names.clone() } else { spine_names };
    let mut legs = vec![];
    let mut tail = vec![];
    for (key, e) in &asset.layout.limbs {
        let role = recipe.limbs().iter().find(|l| j::s(l, "uid") == Some(e.uid.as_str())).and_then(|l| j::s(l, "role")).unwrap_or("");
        if role == "foreleg" || role == "hindleg" {
            let (upper, lower, pastern, paw) = match e.bones.as_slice() {
                [a, b, end] => (bi(a)?, bi(b)?, None, bi(end)?),
                [a, b, c, end] => (bi(a)?, bi(b)?, Some(bi(c)?), bi(end)?),
                _ => bail!("leg {key} needs upper, lower, optional pastern and paw joints"),
            };
            let end = pastern.unwrap_or(paw);
            let pastern = pastern.map(|i| (i, sub(poser.rest[paw], poser.rest[i])));
            let r = [sub(poser.rest[lower], poser.rest[upper]), sub(poser.rest[end], poser.rest[lower])];
            let d = sub(poser.rest[end], poser.rest[upper]);
            let dn = norm(d);
            let pole = norm(sub(r[0], scale(dn, dot(r[0], dn))));
            let mut contacts = vec![];
            for c in ["heel", "toe"] {
                if let Some((_, p)) = asset.contacts.iter().find(|(k, _)| *k == format!("{key}.{c}")) { contacts.push(*p); }
            }
            // Keep the tip's authored attachment on its trajectory even if
            // the rig places the paw pivot farther up the limb.
            let pad_offset = if recipe.get("rig")["pivots"].get(&asset.bones[paw].name).is_some() {
                let end = e.joints.last().ok_or_else(|| anyhow!("missing tip on {key}"))?;
                sub(add(*end, [0., asset.ground, 0.]), poser.rest[paw])
            } else { [0.; 3] };
            legs.push(Leg { key: key.clone(), role: role.into(), parent: bi(&e.parent_bone)?, upper, lower, pastern, paw, pad_offset, r,
                lengths: r.map(len), pole, rest_normal: norm(cross(d, pole)), contacts });
        } else {
            if role == "tail" {
                tail = e.bones[..e.bones.len() - 1].iter().map(|n| bi(n)).collect::<Result<_>>()?;
            }
        }
    }
    let chains = dynamic_chains(asset, recipe, &poser)?;
    let mut ears = vec![];
    for part in recipe.parts() {
        if j::s(part, "part") != Some("drop_ear") { continue; }
        let uid = j::s(part, "uid").unwrap_or("");
        for (suffix, side) in [("_L", 1.0), ("_R", -1.0)] {
            if let (Some(&root), Some(&tip)) = (asset.bone_index.get(&format!("{uid}{suffix}")), asset.bone_index.get(&format!("{uid}_tip{suffix}"))) {
                ears.push(Ear { root, tip, side });
            }
        }
    }
    let chest = asset.layout.limbs.iter().find(|(_, l)| l.role == "foreleg").map(|(_, l)| l.spine_bone.clone())
        .unwrap_or_else(|| spine_names[spine_names.len() / 2].clone());
    let ci = spine_names.iter().position(|n| *n == chest).map(|i| i as isize).unwrap_or(-1);
    let nose = asset.layout.primitives.iter().find(|p| p.tag == "nose").and_then(|p| match &p.shape {
        Shape::Ellipsoid { center, radii, .. } => Some([center[0], center[1] + asset.ground, center[2] + radii[2]]),
        _ => None,
    });
    let names = |r: std::ops::Range<usize>| -> Result<Vec<usize>> { spine_names[r].iter().map(|n| bi(n)).collect() };
    let ns = spine_names.len();
    let trunk_end = ((ci + 1).max(1) as usize).min(ns);
    Ok(Rig {
        legs, tail, ears, nose,
        pelvis: bi(&spine_names[0])?,
        head: bi(&spine_names[ns - 1])?,
        trunk: names(1..trunk_end)?,
        neck: names(((ci + 1).max(0) as usize).min(ns - 1)..ns - 1)?,
        chains,
        poser,
    })
}

struct LegState { leg: usize, stance: bool, target: V3, ik: Ik }

// Optional controls per gait and limb role. Angles use degrees, with
// flexion measured from straight. No species-specific limits are inferred.
#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Articulation {
    girdle_cycle: Vec<V3>,
    bend_limits: Option<[f64; 2]>,
    pastern_end: Option<f64>,
    pastern_cycle: Vec<f64>,
    pastern_follow: f64,
    pastern_bias: f64,
}

impl Articulation {
    fn read(rig: &Rig, leg: &Leg, spec: &Value, bones: &[String]) -> Result<Self> {
        let Some(params) = spec.get("legs").and_then(|legs| legs.get(&leg.role)) else {
            return Ok(Self::default());
        };
        let control: Self = serde_json::from_value(params.clone())
            .map_err(|e| anyhow!("gait legs.{}: {e}", leg.role))?;
        if !control.girdle_cycle.is_empty() {
            anyhow::ensure!(gb_parts::limb::is_girdle(&bones[leg.parent]) &&
                rig.poser.parent[leg.parent].is_some() && control.girdle_cycle.len() >= 3,
                "{} needs a girdle and at least three girdleCycle samples", leg.key);
        }
        if let Some([lo, hi]) = control.bend_limits {
            anyhow::ensure!(0. <= lo && lo < hi && hi <= 180., "{}: invalid bendLimits", leg.key);
        }
        if let Some(end) = control.pastern_end {
            anyhow::ensure!(end > 0. && end <= 1., "{}: invalid pasternEnd", leg.key);
        }
        anyhow::ensure!(control.pastern_cycle.is_empty() ||
            (leg.pastern.is_some() && control.pastern_cycle.len() >= 3),
            "{} needs a pastern and at least three pasternCycle samples", leg.key);
        Ok(control)
    }

    // Uniform periodic Catmull-Rom in this leg's footfall phase.
    fn sample(n: usize, phase: f64, value: impl Fn(usize) -> f64) -> f64 {
        let u = phase * n as f64;
        let t = frac(u);
        let [a,b,c,d] = [n-1,0,1,2].map(|k| value((u as usize + k) % n));
        let m = (c - a) * 0.5;
        let l = (d - b) * 0.5;
        b + t * (m + t * (3. * (c-b) - 2.*m - l + t * (2.*(b-c) + m + l)))
    }

    fn carry(&self, poser: &mut Poser, leg: &Leg, phase: f64) {
        let n = self.girdle_cycle.len();
        if n == 0 { return; }
        let [rise, advance, pitch] = std::array::from_fn(|i|
            Self::sample(n, phase, |k| self.girdle_cycle[k][i]));
        // Author the shoulder path independently of the blade's rotation.
        let g = leg.parent;
        poser.rotate(g, pitch, 0., 0.);
        let arm = poser.rest_local[leg.upper];
        let compensation = sub(arm, quat_rotate(poser.q[g], arm));
        poser.t[g] = add(poser.rest_local[g], add([0., rise, advance], compensation));
    }
}

fn solve_leg(rig: &mut Rig, li: usize, target: V3, pastern: f64, curl: f64, limits: Option<[f64;2]>) -> Ik {
    let leg = &rig.legs[li];
    let p = &mut rig.poser;
    let parent_q = p.world_quat(leg.parent);
    let hip = p.world_pos(leg.upper);
    let lateral = quat_rotate(parent_q, X);
    let [l1, l2] = leg.lengths;
    let distal = leg.pastern.map(|(bone, rest)| {
        let offset = quat_rotate(quat_axis_angle(lateral, pastern * D2R), rest);
        (bone, rest, offset)
    });
    let hock = distal.map_or(target, |(_, _, offset)| sub(target, offset));
    let mut pole = quat_rotate(parent_q, leg.pole);
    let mut goal = hock;
    if let Some([lo, hi]) = limits {
        let delta = sub(hock, hip);
        let axis = if len(delta) > 1e-9 { norm(delta) } else {
            quat_rotate(parent_q, norm(add(leg.r[0], leg.r[1])))
        };
        // Preserve the signed hinge plane as the target passes the rest pole.
        let bend = cross(quat_rotate(parent_q, leg.rest_normal), axis);
        if len(bend) > 1e-8 { pole = norm(bend); }
        let span = |angle: f64| (l1*l1 + l2*l2 + 2.*l1*l2*(angle*D2R).cos()).max(0.).sqrt();
        let dist = clamp(len(delta), span(hi), span(lo));
        if dist != len(delta) { goal = add(hip, scale(axis, dist.max(1e-8))); }
    }
    let mut ik = two_bone(hip, goal, l1, l2, pole);
    if goal != hock {
        ik.clamped = true;
        ik.reach = len(sub(hock, hip)) / (l1+l2);
    }
    let normal = norm(cross(sub(ik.end, hip), pole));
    let q1 = align_quat(leg.r[0], leg.rest_normal, sub(ik.joint, hip), normal);
    let q2 = align_quat(leg.r[1], leg.rest_normal, sub(ik.end, ik.joint), normal);
    let flat = norm([lateral[0], 0.0, lateral[2]]);
    let q_paw = quat_mul(quat_axis_angle(flat, curl * D2R), align_quat(X, Y, flat, Y));
    p.set_world(leg.upper, q1, parent_q);
    p.set_world(leg.lower, q2, q1);
    let paw_parent = if let Some((bone, rest, offset)) = distal {
        let q3 = align_quat(rest, leg.rest_normal, offset, normal);
        p.set_world(bone, q3, q2);
        q3
    } else { q2 };
    p.set_world(leg.paw, q_paw, paw_parent);
    ik
}

fn pose_tail(rig: &mut Rig, wag: f64, lift: f64, phase: f64) {
    let lag = 0.08;
    let n = rig.tail.len() as f64;
    for (i, &b) in rig.tail.iter().enumerate() {
        let dir = match rig.tail.get(i + 1) { Some(&nx) => sub(rig.poser.rest[nx], rig.poser.rest[b]), None => Y };
        let axis = norm(cross(dir, X));
        let mut q = quat_axis_angle(axis, (wag * (TAU * (phase - i as f64 * lag)).sin()) * D2R / n * 1.6);
        if lift != 0.0 { q = quat_mul(quat_axis_angle(X, (lift / n) * D2R), q); }
        rig.poser.q[b] = q;
    }
}

fn set_pelvis(rig: &mut Rig, offset: V3, pitch: f64, yaw: f64, roll: f64) {
    let b = rig.pelvis;
    rig.poser.t[b] = add(rig.poser.rest_local[b], offset);
    rig.poser.rotate(b, pitch, yaw, roll);
}

fn spread(rig: &mut Rig, names: &[usize], pitch: f64, yaw: f64, roll: f64) {
    if names.is_empty() { return; }
    let n = names.len() as f64;
    for &b in names { rig.poser.turn(b, X, pitch / n); }
    if yaw != 0.0 { for &b in names { rig.poser.turn(b, Y, yaw / n); } }
    if roll != 0.0 { for &b in names { rig.poser.turn(b, [0.0, 0.0, 1.0], roll / n); } }
}

fn gait_pose(rig: &mut Rig, controls: &[Articulation], spec: &Value, drop: f64, u: f64) -> (Vec<LegState>, f64) {
    rig.poser.reset();
    let (period, duty, stride, lift) = (j::f(spec, "period", 0.6), j::f(spec, "duty", 0.6), j::f(spec, "stride", 0.5), j::f(spec, "lift", 0.06));
    let speed = stride / (duty * period);
    let wave = |key: &str, harmonic: bool, sin: bool| -> f64 {
        match spec.get(key) {
            Some(o) if !o.is_null() => {
                let h = if harmonic { j::f(o, "harmonic", 1.0) } else { 1.0 };
                let a = TAU * (h * u - j::f(o, "phase", 0.0));
                j::f(o, "amp", 0.0) * if sin { a.sin() } else { a.cos() }
            }
            _ => 0.0,
        }
    };
    let bob = -wave("bob", true, false);
    let pitch = wave("pitch", false, true);
    let flex = wave("flex", false, false);
    let roll = j::f_or(spec, "roll", 0.0) * (TAU * u).sin();
    let yaw = j::f_or(spec, "yaw", 0.0) * (TAU * u).sin();
    set_pelvis(rig, [0.0, bob - drop, 0.0], pitch - flex / 2.0, yaw * 0.5, roll);
    let trunk = rig.trunk.clone();
    spread(rig, &trunk, flex, -yaw, -roll * 0.6);
    let nod = sub_f(spec, "headNod", "bias", 0.0) + wave("headNod", true, true);
    let neck = rig.neck.clone();
    spread(rig, &neck, -(pitch + flex / 2.0) * 0.8 + nod * 0.5, 0.0, 0.0);
    let head = rig.head;
    rig.poser.rotate(head, nod * 0.5, 0.0, 0.0);

    let mut states = vec![];
    for li in 0..rig.legs.len() {
        let (key, role, rest, contacts) = { let l = &rig.legs[li]; (l.key.clone(), l.role.clone(), rig.poser.rest[l.paw], l.contacts.clone()) };
        let offset = spec.get("offsets").and_then(|o| o.get(&key)).and_then(Value::as_f64).unwrap_or(0.0);
        let p = frac(u + offset);
        controls[li].carry(&mut rig.poser, &rig.legs[li], p);
        let params = spec.get("legs").and_then(|l| l.get(&role)).cloned().unwrap_or(Value::Null);
        let (mut dy, mut pastern, mut curl) = (0.0, 0.0, 0.0);
        let (dz, stance);
        let mut pivot_shift = [0.; 3];
        if p < duty {
            stance = true;
            dz = stride / 2.0 - stride * (p / duty);
        } else {
            stance = false;
            let s = (p - duty) / (1.0 - duty);
            let m = -stride * (1.0 - duty) / duty;
            let (s2, s3) = (s * s, s * s * s);
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let h01 = -2.0 * s3 + 3.0 * s2;
            let h11 = s3 - s2;
            dz = h00 * (-stride / 2.0) + h10 * m + h01 * (stride / 2.0) + h11 * m;
            dy = j::f(&params, "lift", lift) * (PI * s).sin();
            let fold_end = j::f(&params, "foldEnd", 0.8);
            let fold = (s / fold_end).min(1.0);
            pastern = j::f_or(&params, "pastern", 0.0) * (PI * (s / controls[li].pastern_end.unwrap_or(0.85)).min(1.0)).sin();
            curl = j::f_or(&params, "curl", 0.0) * (PI * fold).sin().powi(2);
            if s > fold_end {
                let r = (s - fold_end) / (1.0 - fold_end);
                curl -= j::f(&params, "reach", 8.0) * (PI * r).sin();
            }
            // Unfold the lower limb in flight independently of paw curl.
            // Return to neutral before the planted solve takes over.
            let reach_start = j::f(&params, "reachStart", fold_end);
            if s > reach_start {
                let r = (s - reach_start) / (1.0 - reach_start);
                pastern -= j::f(&params, "reachPastern", 0.0) * (PI * r).sin();
            }
            let q = quat_axis_angle(X, curl * D2R);
            let offset = rig.legs[li].pad_offset;
            pivot_shift = sub(offset, quat_rotate(q, offset));
            for c in &contacts {
                let o = quat_rotate(q, sub(*c, rest));
                dy = dy.max(c[1] - rest[1] - o[1] - pivot_shift[1] + 0.004 * (PI * s).sin());
            }
        }
        let target = add([rest[0], rest[1] + dy, rest[2] + dz + j::f_or(&params, "center", 0.0)], pivot_shift);
        let control = &controls[li];
        let angles = &control.pastern_cycle;
        pastern += control.pastern_bias;
        if !angles.is_empty() {
            pastern = Articulation::sample(angles.len(), p, |k| angles[k]);
        } else if rig.legs[li].pastern.is_some() && control.pastern_follow != 0.0 {
            // Track the paw through stance as well as swing. Measure from
            // vertical in the gait plane (+Z forward), after moving the girdle.
            let delta = sub(target, rig.poser.world_pos(rig.legs[li].upper));
            let pitch = (-delta[2]).atan2(-delta[1]).to_degrees();
            pastern += control.pastern_follow * pitch;
        }
        let ik = solve_leg(rig, li, target, pastern, curl, controls[li].bend_limits);
        states.push(LegState { leg: li, stance, target, ik });
    }
    let tail = spec.get("tail").cloned().unwrap_or(Value::Null);
    pose_tail(rig, j::f_or(&tail, "wag", 0.0), j::f_or(&tail, "lift", 0.0), j::f(&tail, "harmonic", 1.0) * u);
    (states, speed)
}

fn planted_legs(rig: &mut Rig) -> Vec<LegState> {
    (0..rig.legs.len()).map(|li| {
        let t = rig.poser.rest[rig.legs[li].paw];
        let ik = solve_leg(rig, li, t, 0.0, 0.0, None);
        LegState { leg: li, stance: true, target: t, ik }
    }).collect()
}

fn idle_pose(rig: &mut Rig, spec: &Value, u: f64) -> Vec<LegState> {
    rig.poser.reset();
    let dur = j::f(spec, "duration", 4.0);
    let breath = (TAU * cycles(1.0 / sub_f(spec, "breath", "period", 2.0), dur) * u).sin();
    let sway = j::f(spec, "sway", 0.0) * (TAU * u).sin();
    set_pelvis(rig, [sway, sub_f(spec, "breath", "lift", 0.0) * breath, 0.0], 0.0, 0.0, -sway * 40.0);
    let trunk = rig.trunk.clone();
    spread(rig, &trunk, sub_f(spec, "breath", "pitch", 0.0) * breath, 0.0, 0.0);
    let s6 = (TAU * u + 0.6).sin();
    let look_yaw = sub_f(spec, "look", "yaw", 0.0) * s6 * smoothstep(0.0, 0.3, s6.abs());
    let lp = sub_f(spec, "look", "pitch", 0.0);
    let neck = rig.neck.clone();
    spread(rig, &neck, lp * (TAU * 2.0 * u).sin(), look_yaw * 0.7, 0.0);
    let head = rig.head;
    rig.poser.rotate(head, -lp * 0.5 * (TAU * 2.0 * u).sin(), look_yaw * 0.3, -look_yaw * 0.2);
    let legs = planted_legs(rig);
    pose_tail(rig, sub_f(spec, "tail", "wag", 0.0), 0.0, cycles(sub_f(spec, "tail", "rate", 1.0), dur) * u);
    legs
}

fn dips(spec: &Value) -> Vec<(f64, f64)> {
    j::rows(spec.get("dips").unwrap_or(&Value::Null)).into_iter().map(|d| (d[0], d[1])).collect()
}

fn dip_amount(spec: &Value, u: f64) -> f64 {
    let mut d = 0f64;
    for (a, b) in dips(spec) {
        let w = (b - a) * 0.3;
        d = d.max(smoothstep(a, a + w, u) * (1.0 - smoothstep(b - w, b, u)));
    }
    d
}

fn head_pitch_deg(p: &Poser, head: usize) -> f64 {
    let f = quat_rotate(p.world_quat(head), [0.0, 0.0, 1.0]);
    (-f[1]).atan2(hypot2(f[0], f[2])) / D2R
}

fn sniff_pose(rig: &mut Rig, spec: &Value, u: f64, reach_neck: f64) -> Vec<LegState> {
    rig.poser.reset();
    let d = dip_amount(spec, u);
    set_pelvis(rig, [0.0, -j::f(spec, "lower", 0.0) * d, -0.01 * d], 0.0, 0.0, 0.0);
    let neck_deg = reach_neck * d;
    let trunk: Vec<usize> = rig.trunk[..rig.trunk.len().saturating_sub(1)].to_vec();
    let chest = rig.trunk.last().copied();
    spread(rig, &trunk, j::f(spec, "trunkPitch", 6.0) * d, 0.0, 0.0);
    if let Some(c) = chest { rig.poser.turn(c, X, j::f(spec, "chestPitch", 14.0) * d); }
    let neck = rig.neck.clone();
    spread(rig, &neck, neck_deg, 0.0, 0.0);
    let dur = j::f(spec, "duration", 3.6);
    let sniff = if d > 0.6 { j::f(spec, "sniffAmp", 0.0) * (TAU * cycles(j::f(spec, "sniffRate", 5.0), dur) * u).sin() * smoothstep(0.6, 1.0, d) } else { 0.0 };
    let ref_bone = rig.neck.last().copied().or(chest).unwrap_or(rig.pelvis);
    let inherited = head_pitch_deg(&rig.poser, ref_bone);
    let head = rig.head;
    rig.poser.rotate(head, j::f(spec, "headPitch", 60.0) * d - inherited + sniff, 0.0, 0.0);
    let legs = planted_legs(rig);
    pose_tail(rig, sub_f(spec, "tail", "wag", 0.0), 0.0, cycles(sub_f(spec, "tail", "rate", 1.0), dur) * u);
    legs
}

fn solve_sniff_reach(rig: &mut Rig, spec: &Value) -> f64 {
    let Some(nose) = rig.nose else { return 55.0 };
    let (a, b) = dips(spec)[0];
    let mid_u = (a + b) / 2.0;
    let target = j::f(spec, "noseHeight", 0.06);
    let mut nose_y = |neck: f64| { sniff_pose(rig, spec, mid_u, neck); rig.poser.carried(rig.head, nose)[1] };
    let (mut lo, mut hi) = (0.0, j::f(spec, "maxNeck", 80.0));
    if nose_y(hi) > target { return hi; }
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if nose_y(mid) > target { lo = mid } else { hi = mid }
    }
    (lo + hi) / 2.0
}

struct Frame { quats: Vec<Quat>, pelvis: V3, ear_pivot: Vec<V3>, head_pitch: f64 }

fn ear_dynamics(frames: &mut [Frame], fps: f64, ears: &[Ear]) {
    let n = frames.len() - 1;
    if ears.is_empty() || n < 2 { return; }
    let dt = 1.0 / fps;
    for (ei, ear) in ears.iter().enumerate() {
        let pos: Vec<V3> = frames.iter().map(|f| f.ear_pivot[ei]).collect();
        let mut target = vec![];
        for i in 0..n {
            let (a, b, c) = (pos[(i + n - 1) % n], pos[i], pos[(i + 1) % n]);
            let ay = (c[1] - 2.0 * b[1] + a[1]) / (dt * dt);
            let az = (c[2] - 2.0 * b[2] + a[2]) / (dt * dt);
            target.push([-0.85 * frames[i].head_pitch + clamp(-1.2 * az, -8.0, 8.0), 2.5 * (-ay - 1.0).max(0.0).powf(0.8)]);
        }
        let sim = |key: usize, freq: f64, zeta: f64, gain: f64| {
            let mut x = target[0][key] * gain;
            let mut v = 0.0;
            let w = TAU * freq;
            let mut out = vec![0.0; n];
            for _ in 0..4 {
                for i in 0..n {
                    for _ in 0..4 {
                        let h = dt / 4.0;
                        v += (w * w * (target[i][key] * gain - x) - 2.0 * zeta * w * v) * h;
                        x += v * h;
                    }
                    out[i] = x;
                }
            }
            out
        };
        let swing = sim(0, 2.4, 0.35, 1.0);
        let splay = sim(1, 2.0, 0.4, 1.0);
        let tip_swing = sim(0, 1.8, 0.3, 0.35);
        let tip_splay = sim(1, 1.6, 0.35, 0.8);
        for (i, f) in frames.iter_mut().enumerate() {
            let k = i % n;
            f.quats[ear.root] = crate::pose::euler_xyz(swing[k] * D2R, 0.0, ear.side * clamp(splay[k], 0.0, 8.0) * D2R);
            f.quats[ear.tip] = crate::pose::euler_xyz(tip_swing[k] * D2R, 0.0, ear.side * clamp(tip_splay[k], 0.0, 7.0) * D2R);
        }
    }
}

fn auto_drop(rig: &mut Rig, controls: &[Articulation], spec: &Value, fps: f64, margin: f64) -> f64 {
    let n = ((j::f(spec, "period", 0.6) * fps).round() as usize).max(8);
    let hip = rig.legs.iter().map(|l| rig.poser.rest[l.upper][1]).fold(f64::INFINITY, f64::min);
    let mut worst = |drop: f64| {
        let mut reach = 0f64;
        for i in 0..n {
            let (legs, _) = gait_pose(rig, controls, spec, drop, i as f64 / n as f64);
            for l in legs { reach = reach.max(l.ik.reach); }
        }
        reach
    };
    if worst(0.0) <= margin { return 0.0; }
    let (mut lo, mut hi) = (0.0, 0.15 * hip);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if worst(mid) > margin { lo = mid } else { hi = mid }
    }
    hi
}

/// Footfall events: touchdown at local phase 0, lift-off at duty, shifted by
/// each foot's offset. Default gaits put left-hind touchdown at t = 0.
pub fn gait_events(spec: &Value, duration: f64) -> Vec<Value> {
    let duty = j::f(spec, "duty", 0.6);
    let r = |x: f64| (x * 1e6).round() / 1e6;
    let mut ev: Vec<(f64, f64, &str, String)> = vec![];
    if let Some(o) = spec.get("offsets").and_then(Value::as_object) {
        for (foot, off) in o {
            let off = off.as_f64().unwrap_or(0.0);
            let down = frac(-off);
            let up = frac(duty - off);
            ev.push((r(down * duration), r(down), "footdown", foot.clone()));
            ev.push((r(up * duration), r(up), "footup", foot.clone()));
        }
    }
    ev.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then_with(|| a.3.cmp(&b.3)));
    ev.into_iter().map(|(t, p, ty, f)| json!({"time": t, "phase": p, "type": ty, "foot": f})).collect()
}

fn bake(rig: &mut Rig, name: &str, duration: f64, fps: f64, bones: &[String], mut pose_at: impl FnMut(&mut Rig, f64) -> (Vec<LegState>, f64)) -> Clip {
    let n = ((duration * fps).round() as usize).max(2);
    let mut frames: Vec<Frame> = vec![];
    let nl = rig.legs.len();
    let (mut clamped, mut max_reach) = (0usize, 0f64);
    let mut carriers: Vec<_> = rig.legs.iter().map(|leg| leg.parent)
        .filter(|&b| gb_parts::limb::is_girdle(&bones[b])).collect();
    carriers.sort_unstable();
    carriers.dedup();
    let mut translations = vec![Vec::with_capacity(n + 1); carriers.len()];
    let mut stance_err = vec![0f64; nl];
    let mut min_sole = vec![f64::INFINITY; nl];
    let mut drift = vec![0f64; nl];
    let mut speed = 0.0;
    for i in 0..=n {
        let u = (i % n) as f64 / n as f64;
        let (legs, sp) = pose_at(rig, u);
        speed = sp;
        let p = &rig.poser;
        for (&bone, values) in carriers.iter().zip(&mut translations) {
            values.push(p.t[bone].map(|x| x as f32));
        }
        frames.push(Frame {
            quats: p.q.clone(), pelvis: p.t[rig.pelvis],
            ear_pivot: rig.ears.iter().map(|e| p.world_pos(e.root)).collect(),
            head_pitch: head_pitch_deg(p, rig.head),
        });
        for ls in &legs {
            let leg = &rig.legs[ls.leg];
            if ls.ik.clamped { clamped += 1; }
            max_reach = max_reach.max(ls.ik.reach);
            let paw = p.world_pos(leg.paw);
            if ls.stance { stance_err[ls.leg] = stance_err[ls.leg].max(len(sub(paw, ls.target))); }
            for c in &leg.contacts {
                let q = p.carried(leg.paw, *c);
                min_sole[ls.leg] = min_sole[ls.leg].min(q[1] - c[1]);
                if speed == 0.0 { drift[ls.leg] = drift[ls.leg].max(len(sub(q, *c))); }
            }
        }
    }
    ear_dynamics(&mut frames, fps, &rig.ears);
    let mut secondary = vec![];
    if !rig.chains.is_empty() {
        let mut quats: Vec<Vec<Quat>> = frames.iter().map(|f| f.quats.clone()).collect();
        let root_t: Vec<V3> = frames.iter().map(|f| f.pelvis).collect();
        secondary = crate::dynamics::simulate(&rig.poser, rig.pelvis, &mut quats, &root_t, &rig.chains, fps, speed);
        for (f, q) in frames.iter_mut().zip(quats) { f.quats = q; }
    }

    let times: Vec<f32> = (0..=n).map(|i| (i as f64 / fps) as f32).collect();
    let mut tracks = vec![];
    for (b, bname) in bones.iter().enumerate() {
        if bname == "root" { continue; }
        let mut vals: Vec<[f32; 4]> = Vec::with_capacity(n + 1);
        let mut moving = false;
        for f in &frames {
            let mut q = f.quats[b];
            if let Some(pv) = vals.last() {
                let d = pv[0] as f64 * q[0] + pv[1] as f64 * q[1] + pv[2] as f64 * q[2] + pv[3] as f64 * q[3];
                if d < 0.0 { q = [-q[0], -q[1], -q[2], -q[3]]; }
            }
            vals.push(q.map(|x| x as f32));
            if q[3].abs() < 0.999999 { moving = true; }
        }
        if moving { tracks.push(Track { bone: b, channel: Channel::Rotation(vals) }); }
    }
    tracks.push(Track { bone: rig.pelvis, channel: Channel::Translation(frames.iter().map(|f| f.pelvis.map(|x| x as f32)).collect()) });
    for (bone, values) in carriers.into_iter().zip(translations) {
        let rest = rig.poser.rest_local[bone].map(|x| x as f32);
        if values.iter().any(|v| *v != rest) {
            tracks.push(Track { bone, channel: Channel::Translation(values) });
        }
    }
    let mut legs_report = Map::new();
    for (li, leg) in rig.legs.iter().enumerate() {
        legs_report.insert(leg.key.clone(), json!({"stanceError": stance_err[li], "minSole": if min_sole[li].is_finite() { json!(min_sole[li]) } else { Value::Null }, "drift": drift[li]}));
    }
    let report = json!({"name": name, "duration": n as f64 / fps, "frames": n + 1, "loop": true, "speed": speed,
        "clamped": clamped, "maxReach": max_reach, "legs": legs_report,
        "secondary": secondary.iter().map(|(c, d)| json!({"chain": c, "peakDeg": (d * 100.0).round() / 100.0})).collect::<Vec<_>>()});
    Clip { name: name.into(), duration: n as f64 / fps, times, tracks, report }
}


/// Merge recipe.motion.clips over the defaults (shallow, per clip).
pub fn clip_specs(recipe: &gb_core::Recipe) -> Map<String, Value> {
    let mut specs = default_specs();
    // Legacy recipes supplied the quadruped gallop under "run". Give a
    // named gallop its own defaults, independent of any animator run clip.
    let named = recipe.get("motion").pointer("/clips/gallop").is_some();
    if named { specs.insert("gallop".into(), specs["run"].clone()); }
    if let Some(m) = recipe.get("motion").get("clips").and_then(Value::as_object) {
        for (k, v) in m {
            let mut base = specs.get(k).and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some(o) = v.as_object() { for (kk, vv) in o { base.insert(kk.clone(), vv.clone()); } }
            specs.insert(k.clone(), Value::Object(base));
        }
    }
    if !named { specs.insert("gallop".into(), specs["run"].clone()); }
    specs
}

/// Minimum keys per locomotion cycle.
pub const MIN_CYCLE_KEYS: f64 = 24.0;
/// Built-in names backed by the quadruped engine, also usable as clip bases.
pub const QUADRUPED_BASES: &[&str] = &["trot", "gallop", "sniff"];

/// Build clips for an assembled creature with the procedural animator (any
/// body plan). Names the animator can't play (trot, gallop,
/// sniff) fall back to the quadruped engine when the body has fore and hind legs.
pub fn build_clips(asset: &Asset, recipe: &gb_core::Recipe, only: Option<&[String]>) -> Result<Vec<Clip>> {
    let rig = crate::anim::AnimRig::from_asset(asset, recipe)?;
    let probe = crate::anim::Animator::new(rig.clone());
    let motion = recipe.get("motion");
    let fps = j::f_or(motion, "fps", 30.0);
    // Authored clips: motion.clips entries with a base clip to restyle or tracks for a new action.
    let authored: Map<String, Value> = motion.get("clips").and_then(Value::as_object).map(|o| o.iter()
        .filter(|(_, v)| v.get("base").is_some() || v.get("tracks").is_some()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    let names: Vec<String> = match only {
        Some(o) => o.to_vec(),
        None => match motion.get("include").and_then(Value::as_array) {
            Some(a) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            None => probe.clips.iter().filter(|c| !matches!(c.as_str(), "regrip" | "hand_feed")).cloned()
                .chain(authored.keys().filter(|k| !probe.clips.contains(k)).cloned()).collect(),
        },
    };
    let poser = Poser::new(asset);
    let chains = dynamic_chains(asset, recipe, &poser)?;
    let parents: Vec<Option<usize>> = asset.bones.iter().map(|b| b.parent).collect();
    let roles: Vec<&str> = recipe.limbs().iter().filter_map(|l| j::s(l, "role")).collect();
    let quadruped = roles.contains(&"foreleg") && roles.contains(&"hindleg");
    let mut clips = vec![];
    for name in &names {
        let spec = authored.get(name);
        let gait_base = spec.and_then(|v| j::s(v, "base")).filter(|b| QUADRUPED_BASES.contains(b));
        if let Some(base) = gait_base {
            anyhow::ensure!(quadruped, "motion.clips.{name}: base {base:?} needs forelegs and hindlegs");
            let overrides = spec.unwrap();
            for key in ["tracks", "overlay", "style", "finWave"] {
                anyhow::ensure!(overrides.get(key).is_none(),
                    "motion.clips.{name}: {key} is not supported with quadruped base {base:?}; set gait controls directly on the clip");
            }
            let mut gait = clip_specs(recipe).remove(base).unwrap();
            gait.as_object_mut().unwrap().extend(overrides.as_object().unwrap().iter()
                .filter(|(k, _)| !matches!(k.as_str(), "base" | "type")).map(|(k, v)| (k.clone(), v.clone())));
            let mut c = bake_quadruped_clip(asset, recipe, name, &gait)?;
            c.report["base"] = json!(base);
            c.report["authored"] = json!(true);
            clips.push(c);
        } else if spec.is_some() || probe.can_play(name) {
            clips.push(crate::anim::record::record(&rig, name, fps, &parents, &poser, &chains, spec)?.clip);
        } else if quadruped && QUADRUPED_BASES.contains(&name.as_str()) {
            let gait = clip_specs(recipe).remove(name).unwrap();
            clips.push(bake_quadruped_clip(asset, recipe, name, &gait)?);
        } else {
            let extra = if quadruped { QUADRUPED_BASES } else { &[] };
            bail!("no clip {name:?} for this rig; available: {}", probe.clips.iter().map(String::as_str).chain(extra.iter().copied()).chain(authored.keys().map(String::as_str)).collect::<Vec<_>>().join(", "));
        }
    }
    Ok(clips)
}

fn bake_quadruped_clip(asset: &Asset, recipe: &gb_core::Recipe, name: &str, spec: &Value) -> Result<Clip> {
    let mut rig = describe_rig(asset, recipe)?;
    let fps = j::f_or(recipe.get("motion"), "fps", 30.0);
    let bones: Vec<String> = asset.bones.iter().map(|b| b.name.clone()).collect();
    let ty = j::s(spec, "type").unwrap_or("");
    let mut clip = match ty {
        "gait" => {
            let controls = rig.legs.iter().map(|leg| Articulation::read(&rig, leg, spec, &bones))
                .collect::<Result<Vec<_>>>()?;
            // Short cycles get an integer multiple of the recipe fps (every
            // original key stays a key) so linear playback between keys
            // doesn't dip or skate the planted paws: at least 24 keys a cycle.
            let period = j::f(spec, "period", 0.6);
            anyhow::ensure!(period.is_finite() && period > 0. && fps.is_finite() && fps > 0.,
                "motion.clips.{name}: expected positive period and FPS");
            let mult = (MIN_CYCLE_KEYS / (period * fps)).ceil().max(1.0);
            anyhow::ensure!(period * (fps * mult) * bones.len() as f64 <= 8_000_000.,
                "motion.clips.{name}: more than 8 million bone samples; check period and FPS");
            let drop = match j::fo(spec, "drop") { Some(d) => d, None => auto_drop(&mut rig, &controls, spec, fps, 0.985) };
            let mut c = bake(&mut rig, name, period, fps * mult, &bones, |r, u| gait_pose(r, &controls, spec, drop, u));
            let rep = c.report.as_object_mut().unwrap();
            rep.insert("drop".into(), json!(drop));
            rep.insert("type".into(), json!("locomotion"));
            rep.insert("gait".into(), json!({"period": spec["period"], "duty": spec["duty"], "offsets": spec["offsets"], "stride": spec["stride"]}));
            rep.insert("events".into(), json!(gait_events(spec, c.duration)));
            c
        }
        "idle" => {
            let mut c = bake(&mut rig, name, j::f(spec, "duration", 4.0), fps, &bones, |r, u| (idle_pose(r, spec, u), 0.0));
            let rep = c.report.as_object_mut().unwrap();
            rep.insert("type".into(), json!("idle"));
            rep.insert("events".into(), json!([]));
            c
        }
        "sniff" => {
            let dur = j::f(spec, "duration", 3.6);
            anyhow::ensure!(dur.is_finite() && dur > 0. && fps.is_finite() && fps > 0. && dur * fps * bones.len() as f64 <= 8_000_000.,
                "motion.clips.{name}: expected positive duration and FPS within the 8 million bone sample limit");
            let rows: Vec<Vec<f64>> = serde_json::from_value(spec["dips"].clone())?;
            anyhow::ensure!(!rows.is_empty() && rows.iter().all(|r| r.len() == 2 && r[0] >= 0. && r[1] <= 1. && r[0] < r[1]),
                "motion.clips.{name}.dips: expected nonempty [start, end] pairs in phase 0..1");
            let reach = solve_sniff_reach(&mut rig, spec);
            let mut c = bake(&mut rig, name, dur, fps, &bones, |r, u| (sniff_pose(r, spec, u, reach), 0.0));
            let (a, b) = dips(spec)[0];
            sniff_pose(&mut rig, spec, (a + b) / 2.0, reach);
            let nose_h = rig.nose.map(|n| rig.poser.carried(rig.head, n)[1]);
            let rep = c.report.as_object_mut().unwrap();
            rep.insert("neckReach".into(), json!(reach));
            rep.insert("type".into(), json!("action"));
            rep.insert("events".into(), json!(dips(spec).iter().map(|(a, b)| json!({"time": (a + b) / 2.0 * dur, "phase": (a + b) / 2.0, "type": "sniff"})).collect::<Vec<_>>()));
            rep.insert("noseHeight".into(), json!(nose_h));
            c
        }
        other => bail!("unknown clip type {other}"),
    };
    clip.report["engine"] = json!("quadruped");
    Ok(clip)
}
