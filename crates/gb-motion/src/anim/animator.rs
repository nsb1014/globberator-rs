//! Procedural animator (Spore-style:
//! legs plan world-space footprints and swing between them, the torso rides
//! at a planned clearance, legless bodies slither, swimmers and fliers use
//! their own profiles, parts animate by capability, actions are written
//! against roles). All maths in recipe space (+Y up, +Z forward); `g[i]` is
//! bone i's posed transform with identity rest rotations.
use super::m3::*;
use super::rig::*;
use gb_core::math::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

pub const IDLE_LOOP: f64 = 6.0;
pub const LEGACY_CLIPS: [&str; 6] = ["idle", "walk", "run", "roar", "wave", "hop"];
pub const GROUND_CLIPS: [&str; 3] = ["walk", "run", "crawl"];
pub const SWIM_CLIPS: [&str; 2] = ["swim", "swim_turn"];
pub const FREE_LOOPS: [&str; 4] = ["bell_pulse", "swim", "fly", "glide"];
pub const FREE_CLIPS: [&str; 8] = ["rim_retract", "bell_pulse", "swim", "swim_turn", "fly", "glide", "fly_to_glide", "glide_to_fly"];
pub const CRAWL_SPEED_FACTOR: f64 = 0.48;
pub const AIR_TRANSITION_LENGTH: f64 = 2.4;
pub const SPRAWL_LIMIT: f64 = 0.35;
const SIDESTEP: f64 = 3.0;
const SIDESTEP_CAP: f64 = 3.2;
const MAX_PELVIS_DROP: f64 = 0.45;
const KNUCKLE_WRIST_TRAVEL: f64 = 15.0 * PI / 180.0;
const CONTACT_SLIP: f64 = 0.02;
pub const STANCE_SHARE: f64 = 0.3;
const TURN_RATE: f64 = 1.6;
const PATH_TURN_RATE: f64 = 1.2;

pub fn step_rate_ease() -> f64 { SIDESTEP_CAP.ln() }

pub fn water_motion(profile: &str) -> Option<(f64, f64)> {
    match profile { "axial_vertical" => Some((1.4, 0.84)), "axial_lateral" => Some((1.0, 0.72)), "paddling" => Some((1.2, 0.48)), _ => None }
}
pub fn air_motion(mode: &str) -> (f64, f64) { if mode == "glide" { (3.2, 1.25) } else { (0.8, 1.15) } }
pub fn air_transition(clip: &str) -> Option<(&'static str, &'static str)> {
    match clip { "fly_to_glide" => Some(("fly", "glide")), "glide_to_fly" => Some(("glide", "fly")), _ => None }
}
pub fn is_free(clip: &str) -> bool { FREE_CLIPS.contains(&clip) }
pub fn is_swim(clip: &str) -> bool { SWIM_CLIPS.contains(&clip) }

pub struct Action { pub length: f64, pub tracks: HashMap<String, Vec<(f64, f64)>> }

pub fn actions() -> &'static HashMap<&'static str, Action> {
    static A: OnceLock<HashMap<&'static str, Action>> = OnceLock::new();
    A.get_or_init(|| {
        let mut m = HashMap::new();
        let mut add = |name: &'static str, length: f64, tracks: &[(&'static str, &[(f64, f64)])]| {
            m.insert(name, Action { length, tracks: tracks.iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect() });
        };
        add("roar", 2.4, &[("head_pitch", &[(0.0, 0.0), (0.5, -26.0), (1.8, -30.0), (2.4, 0.0)]), ("mouth", &[(0.0, 0.0), (0.45, 1.0), (1.9, 1.0), (2.3, 0.0)]),
            ("crouch", &[(0.0, 0.0), (0.35, 0.07), (0.6, -0.03), (1.9, -0.03), (2.4, 0.0)]), ("arms_up", &[(0.0, 0.0), (0.5, 1.0), (1.8, 1.0), (2.4, 0.0)]),
            ("shake", &[(0.0, 0.0), (0.6, 1.0), (1.7, 1.0), (2.0, 0.0)]), ("flap", &[(0.0, 0.0), (0.5, 1.0), (1.8, 1.0), (2.4, 0.0)])]);
        add("wave", 2.6, &[("wave", &[(0.0, 0.0), (0.5, 1.0), (2.1, 1.0), (2.6, 0.0)]), ("head_tilt", &[(0.0, 0.0), (0.5, 12.0), (2.1, 12.0), (2.6, 0.0)]),
            ("mouth", &[(0.0, 0.0), (0.5, 0.35), (2.1, 0.35), (2.6, 0.0)])]);
        add("hop", 1.5, &[("crouch", &[(0.0, 0.0), (0.35, 0.14), (0.48, 0.14), (0.6, -0.02), (1.05, 0.1), (1.25, 0.0), (1.5, 0.0)]),
            ("jump", &[(0.0, 0.0), (0.5, 0.0), (0.78, 1.0), (1.05, 0.0), (1.5, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.4, 10.0), (0.7, -12.0), (1.1, 6.0), (1.5, 0.0)]),
            ("flap", &[(0.0, 0.0), (0.45, 0.0), (0.70, 1.0), (1.0, 1.0), (1.25, 0.0)])]);
        add("reach", 1.8, &[("reach", &[(0.0, 0.0), (0.60, 1.0), (1.12, 0.92), (1.8, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.58, 7.0), (1.12, 5.0), (1.8, 0.0)])]);
        add("grasp", 1.8, &[("reach", &[(0.0, 0.0), (0.66, 1.0), (1.13, 0.86), (1.8, 0.0)]), ("finger_curl", &[(0.0, 0.0), (0.64, 0.0), (0.94, 1.0), (1.48, 1.0), (1.8, 0.0)]),
            ("grasp", &[(0.0, 0.09), (0.52, 0.92), (0.74, 0.95), (0.92, 0.0), (1.55, 0.0), (1.8, 0.09)])]);
        add("takeoff", 1.0, &[("crouch", &[(0.0, 0.0), (0.20, 0.10), (0.37, 0.0), (1.0, 0.0)]), ("jump", &[(0.0, 0.0), (0.37, 0.0), (0.56, 0.72), (1.0, 0.72)]),
            ("flap", &[(0.0, 0.0), (0.44, 0.0), (0.66, 1.0), (1.0, 1.0)])]);
        add("walk_halt", 1.5, &[]);
        add("peck", 0.75, &[("crouch", &[(0.0, 0.0), (0.22, 0.13), (0.40, 0.09), (0.75, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.24, 48.0), (0.40, 22.0), (0.75, 0.0)]),
            ("mouth", &[(0.0, 0.0), (0.21, 0.52), (0.29, 0.0), (0.52, 0.15), (0.75, 0.0)])]);
        add("suction_feed", 0.65, &[("mouth", &[(0.0, 0.0), (0.12, 1.0), (0.25, 0.87), (0.38, 0.0), (0.65, 0.0)])]);
        add("display", 1.5, &[("spread", &[(0.0, 0.0), (0.43, 1.0), (1.04, 1.0), (1.5, 0.0)])]);
        add("regrip", 1.5, &[("hold", &[(0.0, 0.0), (0.30, 1.0), (1.20, 1.0), (1.5, 0.0)]), ("release", &[(0.0, 0.0), (0.30, 0.0), (0.54, 1.0), (0.91, 1.0), (1.20, 0.0), (1.5, 0.0)]),
            ("lift_hand", &[(0.0, 0.0), (0.54, 0.0), (0.72, 1.0), (0.91, 0.0), (1.5, 0.0)])]);
        add("coil", 2.4, &[("coil", &[(0.0, 0.0), (1.1, 1.0), (1.45, 1.0), (2.4, 0.0)])]);
        add("landing", 0.85, &[("crouch", &[(0.0, 0.0), (0.18, 0.14), (0.32, 0.12), (0.85, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.2, 8.0), (0.85, 0.0)])]);
        add("startle", 0.9, &[("crouch", &[(0.0, 0.0), (0.12, 0.07), (0.32, 0.05), (0.9, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.12, -16.0), (0.32, -10.0), (0.9, 0.0)])]);
        add("scan", 2.0, &[("head_yaw", &[(0.0, 0.0), (0.6, 24.0), (1.15, 24.0), (2.0, 0.0)]), ("head_tilt", &[(0.0, 0.0), (0.65, 9.0), (1.15, 9.0), (2.0, 0.0)])]);
        add("hand_feed", 2.0, &[("hand_to_mouth", &[(0.0, 0.0), (0.65, 1.0), (1.22, 1.0), (2.0, 0.0)]), ("mouth", &[(0.0, 0.0), (0.56, 0.7), (0.85, 0.85), (1.1, 0.0), (2.0, 0.0)])]);
        add("bite", 1.25, &[("mouth", &[(0.0, 0.0), (0.27, 0.95), (0.42, 1.0), (0.53, 0.0), (1.25, 0.0)]), ("head_pitch", &[(0.0, 0.0), (0.30, -12.0), (0.53, 15.0), (0.78, 4.0), (1.25, 0.0)])]);
        m
    })
}

pub const DIRECTIONS: [(&str, (f64, f64)); 7] = [("back", (0.0, -1.0)), ("left", (1.0, 0.0)), ("right", (-1.0, 0.0)),
    ("fwd_left", (0.70710678, 0.70710678)), ("fwd_right", (-0.70710678, 0.70710678)), ("back_left", (0.70710678, -0.70710678)), ("back_right", (-0.70710678, -0.70710678))];
pub const TURNS: [(&str, f64); 4] = [("turn_left_90", 90.0), ("turn_right_90", -90.0), ("turn_left_180", 180.0), ("turn_right_180", -180.0)];

pub fn direction_scale(direction: V3, base: &str, upright: bool) -> f64 {
    let (back, side) = match (base, upright) { ("run", false) => (0.6, 0.5), ("run", true) => (0.45, 0.4), _ => (0.7, 0.6) };
    let along = direction[2] / if direction[2] >= 0.0 { 1.0 } else { back };
    let across = direction[0] / side;
    1.0 / (along * along + across * across).sqrt()
}

pub fn paddles(l: &LimbInfo) -> bool { l.role == "fin" || l.motion_cap.as_deref() == Some("paddle") }
pub fn grasps(l: &LimbInfo) -> bool { l.jaws.iter().any(|j| j.role == "grip" || j.role == "digit") }

pub fn membrane_glider(rig: &AnimRig) -> bool {
    rig.limbs.iter().filter(|l| l.role == "leg").count() == 4 && rig.parts.iter().any(|p| p.part == "multianchor_glide_membrane")
}

/// Baked and previewable clips for the rig's motion profile and anatomy.
pub fn available_clips(rig: &AnimRig) -> Vec<String> {
    let profile = rig.locomotion.as_deref();
    let legs = rig.limbs.iter().any(|l| l.role == "leg");
    let arms = rig.limbs.iter().any(|l| l.role == "arm");
    let mut clips: Vec<&str> = vec!["idle", "walk", "run", "roar"];
    if arms { clips.push("wave"); }
    if legs { clips.push("hop"); }
    let mouth = rig.parts.iter().any(|p| p.cap == "mouth" && !p.jaws.is_empty());
    if arms { clips.push("reach"); }
    if rig.limbs.iter().any(grasps) { clips.push("grasp"); }
    let grip_sides: Vec<f64> = rig.limbs.iter().filter(|l| l.role == "arm" && grasps(l)).map(|l| l.side).collect();
    if grip_sides.contains(&-1.0) && grip_sides.contains(&1.0) { clips.push("regrip"); }
    if mouth { clips.push("bite"); }
    if arms && mouth && rig.gait_humanoid { clips.push("hand_feed"); }
    if legs { clips.extend(["landing", "startle", "scan", "walk_halt"]); }
    if legs && mouth { clips.push("peck"); }
    if mouth && profile.map_or(false, |p| water_motion(p).is_some()) { clips.push("suction_feed"); }
    if rig.parts.iter().any(|p| p.part == "cervical_rib_hood") { clips.push("display"); }
    if profile == Some("flight") && membrane_glider(rig) { clips.push("glide"); }
    if rig.bell_center.is_some() { clips.push("bell_pulse"); }
    if rig.bell_rim.is_some() { clips.push("rim_retract"); }
    let mut out: Vec<String> = clips.iter().map(|s| s.to_string()).collect();
    if profile == Some("crawl") {
        if !legs && rig.spine.len() >= 6 && rig.body_len > 6.0 * rig.body_w.max(rig.body_h) { out.push("coil".into()); }
        out.push("crawl".into());
        return out;
    }
    if matches!(profile, Some("axial_vertical" | "axial_lateral")) && rig.spine.len() > 1 { out.push("swim".into()); return out; }
    if profile == Some("paddling") && (rig.limbs.iter().any(paddles) || rig.parts.iter().any(|p| p.cap == "paddle")) { out.push("swim".into()); return out; }
    if profile == Some("flight") && (rig.limbs.iter().any(|l| l.role == "wing") || rig.parts.iter().any(|p| p.cap == "flap")) {
        for c in ["fly", "glide"] { if !out.iter().any(|x| x == c) { out.push(c.into()); } }
        if legs { out.push("takeoff".into()); }
    }
    out
}

#[derive(Clone, Debug)]
pub struct CurlTable { pub v: Vec<V3>, pub bends: Vec<(V3, f64)>, pub frames: Vec<M3>, pub samples: Vec<(f64, f64)>, pub rest: f64 }

#[derive(Clone, Debug)]
pub struct ArmInfo { pub hand: f64, pub span_clearance: Vec<(usize, f64, f64)>, pub floor: f64, pub curl: Option<CurlTable>, pub out: V3 }

/// Per-limb animation state (the Python `st` dict).
#[derive(Clone, Debug)]
pub struct St {
    pub l: usize,
    pub bones: Vec<usize>,
    pub rest_j: Vec<V3>,
    pub lengths: Vec<f64>,
    pub length: f64,
    pub side: f64,
    pub u: f64,
    pub sole_local: V3,
    pub plant: V3,
    pub swinging: bool,
    pub swing_t: f64,
    pub swing_dur: f64,
    pub lift: V3,
    pub phase: f64,
    pub prev_phase: f64,
    pub offset: f64,
    pub walk_offset: f64,
    pub run_offset: f64,
    pub foot: V3,
    pub lift_h: f64,
    pub tip_frame: M3,
    pub pad_roll_surface: Option<Vec<V3>>,
    pub knuckle_local: Option<V3>,
    pub knuckle_level: Option<M3>,
    pub flight_sweep: Option<f64>,
    pub flight_lift: f64,
    pub bend_ref: Vec<Option<V3>>,
    pub reach: f64,
    pub contacts: Option<Contacts>,
    pub stance_ankles: Option<HashMap<&'static str, Vec<(f64, V3)>>>,
    pub footprint_shift: f64,
    pub stance_t: f64,
    pub pivot: Option<V3>,
    pub run_hinge: Option<V3>,
    pub gait_leg: Option<usize>,
    pub fold: Option<Vec<M3>>,
    pub clear: Option<ArmInfo>,
}

pub struct Animator {
    pub rig: AnimRig,
    pub(super) fin_wave: Option<super::fin_wave::FinWave>,
    pub rest: Vec<V3>,
    pub parents: Vec<isize>,
    pub clips: Vec<String>,
    pub locomotion: Option<String>,
    pub spine_progress: HashMap<usize, f64>,
    pub g: Vec<X>,
    pub flag: Vec<bool>,
    pub world: X,
    pub time: f64,
    pub otime: f64,
    pub tail_clock: f64,
    pub speed: f64,
    pub turn: f64,
    pub target_speed: f64,
    pub target_turn: f64,
    pub clip: String,
    pub action: String,
    pub action_t: f64,
    pub look_point: Option<V3>,
    pub hop_from_plant: bool,
    pub st: Vec<St>,
    pub legs: Vec<usize>,
    pub arms: Vec<usize>,
    pub apps: Vec<usize>,
    pub leg_len: f64,
    pub gait_clock: f64,
    pub gait_freq: f64,
    pub duty: f64,
    pub profile: String,
    pub run_progress: f64,
    pub slither_phase: f64,
    pub bob_vel: f64,
    pub prev_bob: f64,
    pub air_height: Option<f64>,
    pub humanoid: bool,
    pub walk_speed: f64,
    pub run_speed: f64,
    pub step_boost: f64,
    pub stand_settle: f64,
    pub walk_settle: f64,
    pub run_settle: f64,
    pub move_dir: V3,
    pub turn_goal: Option<f64>,
    pub turned: f64,
    pub variant: String,
    pub path: Option<Vec<V3>>,
    pub path_index: usize,
    pub path_speed: f64,
    pub path_done: bool,
    pub motion_time: f64,
    pub motion_basis: M3,
    pub reach_target: Option<V3>,
    pub reach_arm: Option<usize>,
    pub grip_pose: Vec<X>,
    pub ground_pitch: f64,
    pub ground_roll: f64,
    pub setup_done: bool,
    /// Recipe-authored actions (motion.clips with tracks).
    pub custom: HashMap<String, Action>,
    /// Tracks added over each loop cycle (phase 0..1) by a custom clip's overlay.
    pub overlay: Option<HashMap<String, Vec<(f64, f64)>>>,
}

fn signed_bend_correction(incoming: V3, outgoing: V3, reference: Option<V3>, minimum: f64, maximum: f64) -> Option<M3> {
    let mut axis = cross(incoming, outgoing);
    let mut ang = angle(incoming, outgoing);
    if len2(axis) < 1e-10 {
        match reference {
            None => return bend_correction(incoming, outgoing, minimum, maximum),
            Some(r) => { axis = r; ang = 0.0; }
        }
    }
    let sign = if reference.map_or(false, |r| dot(axis, r) < 0.0) { -1.0 } else { 1.0 };
    let target = clamp(sign * ang, minimum, maximum);
    if (target - sign * ang).abs() < 1e-7 { return None; }
    Some(rot(axis, sign * target - ang))
}

fn bend_correction(incoming: V3, outgoing: V3, minimum: f64, maximum: f64) -> Option<M3> {
    let ang = angle(incoming, outgoing);
    let target = clamp(ang, minimum, maximum);
    if (ang - target).abs() < 1e-7 { return None; }
    let mut axis = cross(incoming, outgoing);
    if len2(axis) < 1e-10 {
        axis = cross(incoming, RIGHTV);
        if len2(axis) < 1e-10 { axis = cross(incoming, UPV); }
    }
    Some(rot(axis, target - ang))
}

/// True for a leg that sprawls like an arthropod's (leg_pose.sprawls).
pub fn sprawls(rest_joints: &[V3], side: f64, length: f64, limit: f64) -> bool {
    let hip = rest_joints[0];
    let length = length.max(1e-6);
    let side = if side == 0.0 { 1.0 } else { side };
    if rest_joints[1..].iter().map(|j| (j[0] - hip[0]) * side).fold(f64::NEG_INFINITY, f64::max) > limit * length { return true; }
    rest_joints[1..rest_joints.len() - 1].iter().any(|j| j[1] > hip[1] + 0.02 * length)
}

impl Animator {
    pub fn new(rig: AnimRig) -> Animator {
        let rest = rig.rest.clone();
        let parents = rig.parents.clone();
        let clips = available_clips(&rig);
        let n = rest.len();
        let mut a = Animator {
            locomotion: rig.locomotion.clone(), spine_progress: HashMap::new(), g: vec![X::default(); n], flag: vec![false; n],
            world: X::default(), time: 0.0, otime: 0.0, tail_clock: 0.0, speed: 0.0, turn: 0.0, target_speed: 0.0, target_turn: 0.0,
            clip: "idle".into(), action: String::new(), action_t: 0.0, look_point: None, hop_from_plant: false,
            st: vec![], legs: vec![], arms: vec![], apps: vec![], leg_len: rig.leg_len.max(0.05),
            gait_clock: 0.0, gait_freq: 1.0, duty: 0.6, profile: "walk".into(), run_progress: 0.0, slither_phase: 0.0,
            bob_vel: 0.0, prev_bob: 0.0, air_height: None, humanoid: false, walk_speed: 0.0, run_speed: 0.0, step_boost: 1.0,
            stand_settle: 0.0, walk_settle: 0.0, run_settle: 0.0, move_dir: BACKV, turn_goal: None, turned: 0.0, variant: String::new(), path: None,
            path_index: 0, path_speed: 0.0, path_done: false, motion_time: 0.0, motion_basis: I3, reach_target: None, reach_arm: None,
            grip_pose: vec![], ground_pitch: 0.0, ground_roll: 0.0, setup_done: false, custom: HashMap::new(), overlay: None, fin_wave: None,
            rest, parents, clips, rig,
        };
        a.spine_progress = a.compute_spine_progress();
        for li in 0..a.rig.limbs.len() {
            let l = a.rig.limbs[li].clone();
            let jj = l.joints.clone();
            let lengths: Vec<f64> = (1..jj.len()).map(|k| len(sub(jj[k], jj[k - 1]))).collect();
            let length = lengths.iter().sum();
            let mut st = St {
                l: li, bones: l.bones.clone(), rest_j: jj.clone(), lengths, length, side: l.side, u: l.u, sole_local: l.sole_local,
                plant: ZERO, swinging: false, swing_t: 0.0, swing_dur: 0.3, lift: ZERO, phase: 0.0, prev_phase: 0.0, offset: 0.0,
                walk_offset: 0.0, run_offset: 0.0, foot: ZERO, lift_h: 0.1, tip_frame: l.tip_frame, pad_roll_surface: l.pad_roll_surface.clone(),
                knuckle_local: l.knuckle_local, knuckle_level: None, flight_sweep: None, flight_lift: 0.0, bend_ref: vec![], reach: 0.0,
                contacts: l.contacts.clone(), stance_ankles: None, footprint_shift: 0.0, stance_t: 0.0, pivot: None, run_hinge: None,
                gait_leg: None, fold: None, clear: None,
            };
            if let Some(_k) = l.knuckle_local {
                let down = neg(UPV);
                st.knuckle_level = Some(M3::from_quat(rotation_difference(l.tip_frame.col(2), down)));
            }
            if l.family.as_deref() == Some("wing_feathered") {
                let upper = sub(jj[1], jj[0]);
                st.flight_sweep = Some(clamp((-upper[2]).atan2(st.side * upper[0]), 0.0, 45f64.to_radians()));
                let (_, normal) = Self::trunk_gap(&a.trunk(false), jj[0]);
                let flank = normal.map(|n| clamp(n[1], -1.0, 1.0).asin()).unwrap_or(0.0);
                st.flight_lift = clamp(flank, 0.0, l.radii.first().copied().unwrap_or(0.0).atan2(len(upper)));
            }
            st.bend_ref = Self::bend_references(&jj, &l);
            st.reach = Self::straightest_reach(&jj, &l, &st.bend_ref);
            let idx = a.st.len();
            match l.role.as_str() { "leg" => a.legs.push(idx), "arm" => a.arms.push(idx), _ => a.apps.push(idx) }
            a.st.push(st);
        }
        a.humanoid = a.legs.len() == 2 && a.upright();
        a.setup_gait();
        for ai in a.arms.clone() {
            a.st[ai].run_hinge = None;
            if a.st[ai].lengths.len() == 2 {
                let (root, elbow, wrist) = (a.st[ai].rest_j[0], a.st[ai].rest_j[1], a.st[ai].rest_j[2]);
                a.st[ai].run_hinge = a.st[ai].bend_ref.first().copied().flatten();
                if a.st[ai].run_hinge.is_none() {
                    let axis = cross(unit(sub(elbow, root)), unit(sub(wrist, elbow)));
                    if len2(axis) > 1e-8 { a.st[ai].run_hinge = Some(unit(axis)); }
                }
            }
            let (au, aside) = (a.st[ai].u, a.st[ai].side);
            a.st[ai].gait_leg = a.legs.iter().copied().min_by(|&x, &y| {
                let k = |i: usize| (a.st[i].u - au).abs() + if a.st[i].side * aside < 0.0 { 2.0 } else { 0.0 };
                k(x).partial_cmp(&k(y)).unwrap()
            });
        }
        a.stand_settle = a.rig.style.stand_settle.map(|s| s * a.leg_len)
            .unwrap_or_else(|| if a.humanoid { 0.0 } else { a.standing_clearance("idle") });
        let extra = a.rig.style.settle * a.leg_len;
        a.walk_settle = a.standing_clearance("walk") + extra;
        a.run_settle = a.standing_clearance("run") + extra;
        a.setup_done = true;
        a.reset();
        a
    }

    pub fn limb(&self, si: usize) -> &LimbInfo { &self.rig.limbs[self.st[si].l] }

    // ---------------------------------------------------------- gait setup
    pub fn bend_references(jj: &[V3], l: &LimbInfo) -> Vec<Option<V3>> {
        let mut axes = vec![];
        for k in 1..jj.len().saturating_sub(1) {
            let a = sub(jj[k], jj[k - 1]);
            let b = sub(jj[k + 1], jj[k]);
            let axis = cross(a, b);
            axes.push(if len(axis) > 1e-6 * len(a) * len(b) { Some(unit(axis)) } else { None });
        }
        let mut out = vec![];
        for (k, axis) in axes.iter().enumerate() {
            let limited = k < l.joint_limits.len() && l.joint_limits[k].is_some();
            if !limited || (k < l.joint_any.len() && l.joint_any[k]) { out.push(None); continue; }
            let mut axis = *axis;
            if axis.is_none() {
                if let Some(Some(authored)) = l.joint_axes.get(k) {
                    let span = unit(sub(jj[k + 1], jj[k]));
                    let normal = reject(*authored, span);
                    if len2(normal) > 1e-12 { axis = Some(unit(normal)); }
                }
            }
            if axis.is_none() {
                let bent: Vec<usize> = axes.iter().enumerate().filter(|x| x.1.is_some()).map(|x| x.0).collect();
                axis = bent.iter().min_by_key(|&&i| (i as isize - k as isize).abs()).and_then(|&i| axes[i]);
            }
            out.push(axis);
        }
        out
    }

    fn straightest_reach(jj: &[V3], l: &LimbInfo, references: &[Option<V3>]) -> f64 {
        let mut segments: Vec<V3> = jj.windows(2).map(|w| sub(w[1], w[0])).collect();
        let top = l.joint_limits.len().min(jj.len().saturating_sub(2));
        for k in (1..=top).rev() {
            let Some((low, high)) = l.joint_limits[k - 1] else { continue };
            let (incoming, outgoing) = (segments[k - 1], segments[k]);
            let axis = cross(incoming, outgoing);
            let reference = references.get(k - 1).copied().flatten();
            if reference.is_none() && len2(axis) < 1e-12 { continue; }
            let mut rest = angle(incoming, outgoing);
            if let Some(r) = reference { if dot(axis, r) < 0.0 { rest = -rest; } }
            let turn = rot(reference.unwrap_or_else(|| unit(axis)), clamp(0.0, low.to_radians(), high.to_radians()) - rest);
            for s in segments.iter_mut().skip(k) { *s = turn.mv(*s); }
        }
        let total = segments.iter().fold(ZERO, |a, s| add(a, *s));
        len(total).min(segments.iter().map(|s| len(*s)).sum())
    }

    /// Inner joint k's (1-based) signed limits and rest bend axis carried with the incoming span.
    pub fn joint_limits(&self, si: usize, k: usize, incoming: V3, gp: &X) -> Option<(f64, f64, Option<V3>)> {
        let l = self.limb(si);
        let (low, high) = (*l.joint_limits.get(k - 1)?)?;
        let st = &self.st[si];
        let mut reference = st.bend_ref.get(k - 1).copied().flatten();
        if let Some(r) = reference {
            let rest_in = gp.b.mv(sub(st.rest_j[k], st.rest_j[k - 1]));
            reference = Some(arc(unit(rest_in), unit(incoming)).mv(gp.b.mv(r)));
        }
        Some((low.to_radians(), high.to_radians(), reference))
    }

    pub fn limit_bend(&self, si: usize, k: usize, incoming: V3, outgoing: V3, gp: &X) -> Option<M3> {
        let (low, high, reference) = self.joint_limits(si, k, incoming, gp)?;
        signed_bend_correction(incoming, outgoing, reference, low, high)
    }

    pub fn restore_length(&self, si: usize, j: Vec<V3>, gp: &X, length: f64, held: &[usize]) -> Vec<V3> {
        let root = j[0];
        let n = j.len();
        let bent = |points: &[V3], k: usize, delta: f64, axis: V3| -> Vec<V3> {
            let turn = rot(axis, delta);
            let mut out = points[..=k].to_vec();
            for p in &points[k + 1..] { out.push(add(points[k], turn.mv(sub(*p, points[k])))); }
            out
        };
        for k in 1..n.saturating_sub(1) {
            if held.contains(&k) { continue; }
            let (incoming, outgoing) = (sub(j[k], j[k - 1]), sub(j[k + 1], j[k]));
            let limits = self.joint_limits(si, k, incoming, gp);
            let axis = cross(incoming, outgoing);
            if len2(axis) < 1e-12 { continue; }
            let axis = unit(axis);
            let ang = angle(incoming, outgoing);
            let (lo, hi) = match limits {
                None => (0.0, PI * 0.95),
                Some((mut low, mut high, reference)) => {
                    if reference.map_or(false, |r| dot(axis, r) < 0.0) { let t = low; low = -high; high = -t; }
                    (low.max(0.0), high.max(0.0))
                }
            };
            let (mut a, mut b) = (lo - ang, hi - ang);
            if a >= b { continue; }
            let gap = |d: f64| len(sub(*bent(&j, k, d, axis).last().unwrap(), root)) - length;
            let (mut fa, fb) = (gap(a), gap(b));
            if fa * fb > 0.0 { continue; }
            for _ in 0..30 {
                let mid = 0.5 * (a + b);
                let fm = gap(mid);
                if fa * fm <= 0.0 { b = mid; } else { a = mid; fa = fm; }
            }
            return bent(&j, k, 0.5 * (a + b), axis);
        }
        j
    }

    fn upright(&self) -> bool {
        let pts: Vec<V3> = self.rig.spine.iter().map(|&b| self.rest[b]).collect();
        if pts.len() < 2 { return false; }
        let rise = pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max) - pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let run = pts.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max) - pts.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        rise > run
    }

    fn setup_gait(&mut self) {
        let n = self.legs.len();
        if n == 0 {
            self.walk_speed = clamp(self.rig.body_len * 0.35, 0.2, 2.0);
            self.run_speed = self.walk_speed * 2.2;
            return;
        }
        let mut groups: Vec<(String, Vec<usize>)> = vec![];
        for &li in &self.legs {
            let uid = self.limb(li).uid.clone();
            match groups.iter_mut().find(|g| g.0 == uid) { Some(g) => g.1.push(li), None => groups.push((uid, vec![li])) }
        }
        groups.sort_by(|a, b| self.st[a.1[0]].u.partial_cmp(&self.st[b.1[0]].u).unwrap());
        let p = groups.len();
        for (gi, (_, members)) in groups.iter().enumerate() {
            for &si in members {
                let side = self.st[si].side;
                let (left, center) = (side >= 0.0, side == 0.0);
                let mut off = if n == 1 { 0.0 } else if p == 1 { if left { 0.0 } else { 0.5 } }
                    else if p == 2 { (if left { 0.0 } else { 0.5 }) + if gi == 1 { 0.25 } else { 0.0 } }
                    else { ((gi % 2) as f64 * 0.5 + gi as f64 * 0.06 + if left { 0.0 } else { 0.5 }) % 1.0 };
                if center && n > 1 { off = (gi as f64 * 0.5 + 0.25) % 1.0; }
                self.st[si].offset = off;
                self.st[si].walk_offset = off;
                self.st[si].run_offset = if p == 2 { ((if left { 0.0 } else { 0.5 }) + if gi == 1 { 0.5 } else { 0.0 }) % 1.0 } else { off };
            }
        }
        // Authored phase offsets (style.offsets by limb key, then uid).
        for &si in &self.legs.clone() {
            let (key, uid) = (self.limb(si).key.clone(), self.limb(si).uid.clone());
            if let Some(&(w, r)) = self.rig.style.offsets.get(&key).or_else(|| self.rig.style.offsets.get(&uid)) {
                if let Some(w) = w { self.st[si].walk_offset = w.rem_euclid(1.0); self.st[si].offset = self.st[si].walk_offset; }
                if let Some(r) = r { self.st[si].run_offset = r.rem_euclid(1.0); }
            }
        }
        let l = self.leg_len;
        let mut cap = self.stride_cap();
        self.step_boost = 1.0;
        let mut sweep = self.legs.iter().filter(|&&si| { let s = &self.st[si]; sprawls(&s.rest_j, s.side, s.length, SPRAWL_LIMIT) })
            .map(|&si| { let s = &self.st[si]; let d = sub(*s.rest_j.last().unwrap(), s.rest_j[0]); 2.0 * hypot2(d[0], d[2]) * 30f64.to_radians().sin() })
            .fold(f64::INFINITY, f64::min);
        for &si in &self.legs.clone() {
            if self.st[si].knuckle_level.is_some() && self.st[si].lengths.len() == 2 {
                let height = self.st[si].rest_j[0][1] - 0.1 * l;
                let ends: Vec<f64> = [-KNUCKLE_WRIST_TRAVEL, KNUCKLE_WRIST_TRAVEL].iter().map(|&a| Self::knuckle_wrist_z(&self.st[si], height, a)).collect();
                let travel = (0.02 * l).max(0.9 * (ends[1] - ends[0]).abs());
                sweep = sweep.min(travel);
            }
        }
        let stride = (0.6 * l).min(cap).min(sweep);
        let point_cap = self.fit_point_footprints(stride, cap);
        sweep = sweep.min(point_cap);
        if sweep < (0.6 * l).min(cap) {
            self.step_boost = ((0.6 * l).min(cap) / sweep).min(1.6);
            cap = sweep;
        }
        cap = cap.min(point_cap);
        let ks = self.rig.style.stride;
        let mut strides: [(&str, f64); 2] = [("walk", (0.6 * l * ks).min(cap)), ("run", (0.95 * l * ks).min(cap))];
        if self.humanoid {
            for &si in &self.legs.clone() {
                if self.st[si].knuckle_level.is_some() { continue; }
                let mut ankles = HashMap::new();
                let reach = 0.985 * self.st[si].reach;
                for (profile, stride) in strides.iter_mut() {
                    if *profile == "walk" && self.limb(si).walk_sole_z.is_none() { continue; }
                    let samples = self.stance_ankles(si, profile);
                    for (fraction, ankle) in &samples {
                        if fraction.abs() < 1e-6 { continue; }
                        let dy = (ankle[1] + MAX_PELVIS_DROP * l).min(0.0);
                        let room = (reach * reach - ankle[0] * ankle[0] - dy * dy).max(0.0).sqrt();
                        let half = (room - 1f64.copysign(*fraction) * ankle[2]) / fraction.abs();
                        *stride = stride.min(2.0 * half.max(0.02 * l));
                    }
                    ankles.insert(if *profile == "walk" { "walk" } else { "run" }, samples);
                }
                self.st[si].stance_ankles = Some(ankles);
            }
        }
        self.walk_speed = strides[0].1 * self.freq("walk") / self.duty_of("walk");
        self.run_speed = strides[1].1 * self.freq("run") / self.duty_of("run");
    }

    fn stance_ankles(&self, si: usize, profile: &str) -> Vec<(f64, V3)> {
        let st = &self.st[si];
        let (root, end) = (st.rest_j[0], *st.rest_j.last().unwrap());
        let sole = st.sole_local;
        let center = if profile == "walk" { self.limb(si).walk_sole_z.unwrap_or(sole[2]) } else { sole[2] };
        let contact = [end[0] + sole[0] - root[0], -root[1], sole[2] - center];
        (0..17).map(|k| {
            let t = k as f64 / 16.0;
            let (pitch, pivot) = self.foot_roll(si, Some(t), Some(profile));
            let basis = self.foot_basis(si, pitch);
            (1.0 - 2.0 * t, add(sub(contact, sole), sub(pivot, basis.mv(pivot))))
        }).collect()
    }

    fn fit_point_footprints(&mut self, stride: f64, reach_cap: f64) -> f64 {
        let mut tracks: Vec<(f64, Vec<(f64, [f64; 4], usize)>)> = vec![];
        for &si in &self.legs {
            let st = &self.st[si];
            if self.limb(si).stance.as_deref() != Some("point") || st.side == 0.0 { continue; }
            let jj = &st.rest_j;
            let ankle = *jj.last().unwrap();
            let mut points = vec![jj[jj.len() - 2], ankle, add(ankle, st.sole_local)];
            if let Some(c) = &st.contacts { for o in [c.heel, c.sole, c.toe] { points.push(add(ankle, o)); } }
            let radii = &self.limb(si).radii;
            let radius = radii.iter().rev().take(2).copied().fold(0.0, f64::max);
            let shift = jj[0][2] - ankle[2];
            let b = [points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min) - radius, points.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max) + radius,
                points.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min) + shift - radius, points.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max) + shift + radius];
            match tracks.iter_mut().find(|t| t.0 == st.side) { Some(t) => t.1.push((jj[0][2], b, si)), None => tracks.push((st.side, vec![(jj[0][2], b, si)])) }
        }
        let mut cap = f64::INFINITY;
        for (_, track) in tracks.iter_mut() {
            track.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let mut gaps = vec![];
            for i in 0..track.len() {
                let rear = track[i].1;
                for jx in i + 1..track.len() {
                    let front = track[jx].1;
                    if rear[0] <= front[1] && front[0] <= rear[1] { gaps.push((i, jx, front[2] - rear[3])); }
                }
            }
            let mut forward = vec![0.0; track.len()];
            let mut backward = vec![0.0; track.len()];
            for &(i, jx, gap) in &gaps { forward[jx] = f64::max(forward[jx], forward[i] + stride - gap); }
            for &(i, jx, gap) in gaps.iter().rev() { backward[i] = f64::min(backward[i], backward[jx] - stride + gap); }
            let room = 0.5 * stride.min((reach_cap - stride).max(0.0));
            let shifts: Vec<f64> = forward.iter().zip(&backward).map(|(a, b)| clamp((a + b) * 0.5, -room, room)).collect();
            for (row, shift) in track.iter().zip(&shifts) { self.st[row.2].footprint_shift = *shift; }
            for &(i, jx, gap) in &gaps { cap = cap.min((0.02 * self.leg_len).max(gap + shifts[jx] - shifts[i])); }
        }
        cap
    }

    fn stride_cap(&self) -> f64 {
        let mut half = f64::INFINITY;
        for &si in &self.legs {
            let st = &self.st[si];
            let rj = &st.rest_j;
            let hip = sub(rj[0], [0.0, 0.1 * self.leg_len, 0.0]);
            let mut v = sub(*rj.last().unwrap(), hip);
            v[2] = 0.0;
            let r = (if self.humanoid { 0.985 } else { 0.94 }) * st.reach;
            let disc = v[2] * v[2] - (len2(v) - r * r);
            if disc <= 0.0 { half = half.min(0.02); continue; }
            half = half.min(-v[2] + disc.sqrt()).min(v[2] + disc.sqrt());
        }
        2.0 * half.max(0.02) * 0.9
    }

    fn standing_clearance(&self, profile: &str) -> f64 {
        let mut drop = 0f64;
        let speed = if profile == "run" { self.run_speed } else { self.walk_speed };
        let half_stride = if profile == "idle" { 0.0 } else { speed * self.duty_of(profile) / self.freq(profile) * 0.5 };
        for &si in &self.legs {
            let st = &self.st[si];
            let (hip, sole) = (st.rest_j[0], *st.rest_j.last().unwrap());
            let forward = if profile == "idle" { sole[2] - hip[2] } else { half_stride };
            let horizontal = hypot2(sole[0] - hip[0], forward);
            let reach = (if self.humanoid { 0.985 } else { 0.94 }) * st.reach;
            let vertical = (reach * reach - horizontal * horizontal).max(0.0).sqrt();
            drop = drop.max(hip[1] + st.sole_local[1] - vertical);
            if let Some(ankles) = st.stance_ankles.as_ref().and_then(|a| a.get(profile)) {
                for (fraction, ankle) in ankles {
                    let fore_aft = ankle[2] + fraction * half_stride;
                    let vertical = (reach * reach - ankle[0] * ankle[0] - fore_aft * fore_aft).max(0.0).sqrt();
                    drop = drop.max(-ankle[1] - vertical);
                }
            }
        }
        drop.min(MAX_PELVIS_DROP * self.leg_len)
    }

    pub fn duty_of(&self, p: &str) -> f64 {
        if p == "crawl" { return 0.75f64.max(self.duty_of("walk")); }
        match p { "walk" => if let Some(d) = self.rig.style.duty_walk { return d; }, "run" => if let Some(d) = self.rig.style.duty_run { return d; }, _ => {} }
        let n = self.legs.len();
        if n == 1 { return if p == "walk" { 0.45 } else { 0.35 }; }
        if p == "run" { return if n == 2 { 0.38 } else if n <= 4 { 0.42 } else { 0.45 }; }
        if n == 2 { 0.6 } else if n == 4 { 0.75 } else if n <= 4 { 0.65 } else { 0.55 }
    }

    pub fn freq(&self, p: &str) -> f64 { self.natural_freq(p) * self.rig.style.frequency }

    fn natural_freq(&self, p: &str) -> f64 {
        if p == "crawl" { return 0.67 * self.natural_freq("walk"); }
        if self.humanoid { return 1.0 / ((if p == "run" { 0.77 } else { 1.1 }) * self.leg_len.sqrt()); }
        let mut s = (if p == "walk" { 1.1 } else { 1.75 }) * self.step_boost;
        if self.legs.len() == 1 { s *= 0.9; }
        s / self.leg_len.sqrt()
    }

    pub fn cycle_length(&self) -> f64 {
        match self.clip.as_str() {
            "rim_retract" => 0.73,
            "bell_pulse" => 1.6,
            // Authored style.frequency slows or quickens free strokes (1 = the runtime's period).
            c if is_swim(c) => water_motion(self.locomotion.as_deref().unwrap_or("")).map(|w| w.0).unwrap_or(1.0) * if c == "swim_turn" { 2.0 } else { 1.0 } / self.rig.style.frequency,
            "fly" | "glide" => air_motion(&self.clip).0 / self.rig.style.frequency,
            c if air_transition(c).is_some() => AIR_TRANSITION_LENGTH,
            c if GROUND_CLIPS.contains(&c) && self.legs.is_empty() => 1.0 / self.slither_rate().max(0.05),
            _ => 1.0 / self.freq(&self.profile.clone()).max(0.01),
        }
    }

    // ------------------------------------------------------------ control
    pub fn ground_at(&self, p: V3) -> V3 { [p[0], 0.0, p[2]] }

    fn reset(&mut self) {
        self.time = 0.0; self.otime = 0.0; self.gait_clock = 0.0; self.motion_time = 0.0; self.tail_clock = 0.0;
        self.motion_basis = self.world.b;
        self.plant_feet();
        self.pose();
    }

    pub fn plant_feet(&mut self) {
        for si in self.legs.clone() {
            let home = if self.st[si].knuckle_level.is_some() { self.home(si) } else { add(*self.st[si].rest_j.last().unwrap(), self.st[si].sole_local) };
            let p = self.ground_at(self.world.apply(home));
            let st = &mut self.st[si];
            st.plant = p; st.foot = p; st.swinging = false;
            st.phase = st.offset; st.prev_phase = st.offset; st.stance_t = 0.0;
        }
    }

    pub fn ground_variant(&self, name: &str) -> Option<Variant> {
        if self.legs.is_empty() { return None; }
        if let Some((_, deg)) = TURNS.iter().find(|t| t.0 == name) {
            if self.clips.iter().any(|c| c == "walk") { return Some(Variant::Turn(deg.to_radians())); }
        }
        let (base, rest) = name.split_once('_')?;
        if !matches!(base, "walk" | "run") || !self.clips.iter().any(|c| c == base) { return None; }
        if let Some((_, (x, z))) = DIRECTIONS.iter().find(|d| d.0 == rest) { return Some(Variant::Direction(base.to_string(), [*x, 0.0, *z])); }
        let rate = if base == "walk" { 0.6 } else { 0.9 };
        match rest { "turn_left" => Some(Variant::Curve(base.to_string(), rate)), "turn_right" => Some(Variant::Curve(base.to_string(), -rate)), _ => None }
    }

    pub fn can_play(&self, name: &str) -> bool { self.clips.iter().any(|c| c == name) || self.ground_variant(name).is_some() }

    fn play_variant(&mut self, name: &str, spec: Variant) -> bool {
        match spec {
            Variant::Turn(t) => { self.play("idle"); self.variant = name.into(); self.turn_goal = Some(t); self.turned = 0.0; true }
            Variant::Direction(base, dir) | Variant::CurveDir(base, dir, _) => {
                let same = self.moving() && self.variant.split_once('_').map(|x| x.1) == name.split_once('_').map(|x| x.1);
                self.play(&base);
                self.variant = name.into();
                self.move_dir = dir;
                let upright = self.humanoid || self.legs.len() <= 2;
                let mut speed = self.target_speed * direction_scale(dir, &base, upright);
                if let Some(limit) = self.sideways_speed_limit(Some(self.duty_of(&base))) {
                    if dir[0].abs() > 1e-6 { speed = speed.min(limit / dir[0].abs()); }
                }
                self.target_speed = speed;
                if !same { self.speed = speed; self.prime(); }
                true
            }
            Variant::Curve(base, rate) => {
                let same = self.moving() && self.variant.split_once('_').map(|x| x.1) == name.split_once('_').map(|x| x.1);
                self.play(&base);
                self.variant = name.into();
                self.target_turn = rate;
                if !same { self.turn = rate; }
                true
            }
        }
    }

    pub fn play(&mut self, name: &str) -> bool {
        if !self.clips.iter().any(|c| c == name) {
            return match self.ground_variant(name) { Some(v) => self.play_variant(name, v), None => false };
        }
        self.move_dir = BACKV;
        self.turn_goal = None;
        self.path = None;
        self.variant.clear();
        if name == "walk_halt" {
            if !self.moving() || self.clip != "walk" { self.play("walk"); }
            self.play("idle");
            self.action = name.into();
            self.action_t = 0.0;
            return true;
        }
        if actions().contains_key(name) || self.custom.contains_key(name) {
            if is_free(&self.clip) { self.play("idle"); }
            self.hop_from_plant = name == "hop" && self.legs.len() == 1 && !self.moving() && !self.st[self.legs[0]].swinging;
            if name == "regrip" {
                self.grip_pose = self.g.clone();
                self.clip = "idle".into();
                self.speed = 0.0; self.target_speed = 0.0; self.turn = 0.0; self.target_turn = 0.0;
            }
            self.action = name.into();
            self.action_t = 0.0;
            return true;
        }
        let was_free = is_free(&self.clip);
        let moving_change = !self.legs.is_empty() && matches!(self.clip.as_str(), "idle" | "walk" | "run")
            && matches!(self.profile.as_str(), "walk" | "run") && matches!(name, "walk" | "run") && self.moving();
        self.clip = name.into();
        if moving_change {
            self.profile = name.into();
            self.target_speed = if name == "run" { self.run_speed } else { self.walk_speed };
            return true;
        }
        if is_free(name) {
            self.action.clear();
            self.motion_time = 0.0;
            self.motion_basis = self.world.b;
            let s = self.free_speed(0.0);
            self.target_speed = s; self.speed = s;
            self.turn = 0.0; self.target_turn = 0.0;
            self.pose();
            return true;
        }
        match name {
            "walk" => { self.target_speed = self.walk_speed; self.speed = self.walk_speed; self.profile = "walk".into(); }
            "run" => { self.target_speed = self.run_speed; self.speed = self.run_speed; self.profile = "run".into(); }
            "crawl" => {
                let s = CRAWL_SPEED_FACTOR * self.walk_speed;
                self.target_speed = s; self.speed = s;
                self.gait_clock = 0.0; self.slither_phase = 0.0;
                self.profile = "crawl".into();
            }
            _ => { self.target_speed = 0.0; if self.profile == "crawl" { self.profile = "walk".into(); } }
        }
        self.apply_profile();
        if GROUND_CLIPS.contains(&name) {
            self.prime();
            if name == "crawl" && self.legs.is_empty() { self.pose(); }
        } else if was_free {
            self.speed = 0.0; self.turn = 0.0; self.target_turn = 0.0;
            self.plant_feet();
            self.pose();
        }
        true
    }

    pub fn run_weight(&self) -> f64 { smooth(self.run_progress) }

    fn transition_step(&mut self, dt: f64) {
        let target = if self.profile == "run" { 1.0 } else { 0.0 };
        if self.run_progress == target { return; }
        let duration = (0.5 / self.freq("walk")).max((self.run_speed - self.walk_speed).abs() / (3.0 * self.walk_speed.max(0.3)));
        self.run_progress = move_toward(self.run_progress, target, dt / duration);
        let w = self.run_weight();
        self.duty = (1.0 - w) * self.duty_of("walk") + w * self.duty_of("run");
        for si in self.legs.clone() {
            let st = &mut self.st[si];
            let delta = (st.run_offset - st.walk_offset + 0.5).rem_euclid(1.0) - 0.5;
            st.offset = (st.walk_offset + w * delta).rem_euclid(1.0);
        }
    }

    fn apply_profile(&mut self) {
        self.run_progress = if self.profile == "run" { 1.0 } else { 0.0 };
        self.duty = self.duty_of(&self.profile.clone());
        let run = self.profile == "run";
        for si in self.legs.clone() { let st = &mut self.st[si]; st.offset = if run { st.run_offset } else { st.walk_offset }; }
    }

    fn lift_height(&self) -> f64 {
        let lift = if self.profile == "crawl" { self.leg_len * 0.10 }
            else if self.humanoid { self.leg_len * if self.profile == "walk" { 0.11 } else { 0.15 } }
            else { self.leg_len * if self.profile == "walk" { 0.16 } else { 0.18 } };
        let hips: Vec<f64> = self.legs.iter().map(|&si| { let s = &self.st[si]; s.rest_j[0][1] - add(*s.rest_j.last().unwrap(), s.sole_local)[1] }).collect();
        let lift = if hips.is_empty() { lift } else { lift.min(0.35 * hips.iter().copied().fold(f64::INFINITY, f64::min)) };
        lift * self.rig.style.lift
    }

    fn gait_reference(&self) -> (f64, f64) {
        if self.profile == "crawl" { return (self.freq("crawl"), CRAWL_SPEED_FACTOR * self.walk_speed); }
        let w = self.run_weight();
        ((1.0 - w) * self.freq("walk") + w * self.freq("run"), (1.0 - w) * self.walk_speed + w * self.run_speed)
    }

    fn step_freq(&self) -> f64 {
        let (f, rf) = self.gait_reference();
        let across = (self.speed * self.move_dir[0]).abs();
        let along = (self.speed * self.move_dir[2]).abs();
        let turning = self.turn.abs() * 0.5 * self.rig.body_len;
        let sidestep = SIDESTEP * across.max(turning);
        let pace = along.max(sidestep);
        let cap = if sidestep > along { SIDESTEP_CAP } else { 1.6 };
        let mut freq = (f * clamp(pace / rf.max(0.01), 0.0, cap)).max(0.6 * f);
        if let Some(width) = self.stance_half_width() {
            if across.max(turning) > 1e-6 {
                let needed = across.max(turning) * self.duty / (2.0 * STANCE_SHARE * width);
                freq = freq.max(needed.min(SIDESTEP_CAP * f));
            }
        }
        freq
    }

    fn ease_step_rate(&mut self, dt: f64) {
        let target = self.step_freq();
        let most = step_rate_ease() * self.freq(&self.profile.clone()) * dt;
        let change = (target.max(1e-6) / self.gait_freq.max(1e-6)).ln();
        self.gait_freq = self.gait_freq.max(1e-6) * clamp(change, -most, most).exp();
    }

    fn turn_for_step_rate(&self, freq: f64) -> f64 {
        let (f, rf) = self.gait_reference();
        if freq >= SIDESTEP_CAP * f - 1e-9 { return f64::INFINITY; }
        let mut turning = freq * rf / (f * SIDESTEP);
        if let Some(width) = self.stance_half_width() { turning = turning.min(freq * 2.0 * STANCE_SHARE * width / self.duty.max(1e-6)); }
        turning / (0.5 * self.rig.body_len).max(1e-6)
    }

    pub fn stance_half_width(&self) -> Option<f64> {
        let width = self.legs.iter().filter(|&&si| self.st[si].side != 0.0).map(|&si| self.st[si].rest_j.last().unwrap()[0].abs()).fold(f64::INFINITY, f64::min);
        let width = if width.is_finite() { width } else { 0.0 };
        if width > 0.02 * self.leg_len { Some(width) } else { None }
    }

    fn sideways_speed_limit(&self, duty: Option<f64>) -> Option<f64> {
        let width = self.stance_half_width()?;
        let duty = duty.unwrap_or(self.duty);
        Some(2.0 * STANCE_SHARE * width * SIDESTEP_CAP * self.freq(&self.profile) / duty.max(1e-6))
    }

    pub fn prime(&mut self) {
        if self.legs.is_empty() { return; }
        self.gait_freq = self.step_freq();
        let stride = self.speed * self.duty / self.gait_freq;
        let fwd = self.world.b.mv(self.move_dir);
        for si in self.legs.clone() {
            let p = (self.gait_clock + self.st[si].offset).rem_euclid(1.0);
            self.st[si].phase = p; self.st[si].prev_phase = p;
            let rest_fp = self.rest_footprint(si, 0.0);
            self.st[si].stance_t = if p < self.duty { p / self.duty } else { 0.0 };
            if p < self.duty {
                self.st[si].swinging = false;
                let plant = self.ground_at(add(rest_fp, scale(fwd, stride * (0.5 - p / self.duty))));
                self.st[si].plant = plant; self.st[si].foot = plant;
            } else {
                let s = (p - self.duty) / (1.0 - self.duty);
                self.st[si].swinging = true;
                self.st[si].swing_dur = (1.0 - self.duty) / self.gait_freq;
                self.st[si].swing_t = s;
                self.st[si].lift_h = self.lift_height();
                let lift = self.ground_at(add(rest_fp, scale(fwd, -0.5 * stride - self.speed * s * self.st[si].swing_dur)));
                self.st[si].lift = lift; self.st[si].plant = lift;
                self.swing_foot(si, s, true);
            }
        }
        self.pose();
    }

    pub fn advance_to(&mut self, t: f64, dt: f64) { while self.time < t - 1e-6 { self.step(dt.min(t - self.time)); } }

    // -------------------------------------------------------------- update
    pub fn moving(&self) -> bool { self.speed.abs() > 0.02 || self.turn.abs() > 0.05 }

    pub fn step(&mut self, dt: f64) {
        self.time += dt;
        if is_free(&self.clip) { self.step_free(dt); self.pose(); return; }
        if let Some(goal) = self.turn_goal {
            let limit = self.turn_limit(TURN_RATE, 2.0);
            self.target_turn = clamp(3.0 * (goal - self.turned), -limit, limit);
        } else if self.path.is_some() {
            self.steer_path();
        }
        // Deceleration floor in leg lengths, not metres (the Python's 0.3 m/s stopped small bodies in a frame).
        self.speed = move_toward(self.speed, self.target_speed, dt * self.walk_speed.max(0.3 * self.leg_len.min(1.0)) * 3.0);
        let mut accel = 4.0;
        if self.turn_goal.is_some() && !self.legs.is_empty() { accel = f64::min(accel, self.turn_limit(TURN_RATE, 2.0) * self.gait_freq.max(0.5)); }
        self.turn = move_toward(self.turn, self.target_turn, dt * accel);
        if !self.legs.is_empty() {
            let most = self.turn_for_step_rate(self.gait_freq * (step_rate_ease() * self.freq(&self.profile.clone()) * dt).exp());
            self.turn = clamp(self.turn, -most, most);
        }
        self.turned += self.turn * dt;
        let posed_world = self.world;
        self.world.b = self.world.b.mul(&rot(UPV, self.turn * dt));
        self.world.o = add(self.world.o, scale(self.world.b.mv(self.move_dir), self.speed * dt));
        if !self.action.is_empty() {
            self.action_t += dt;
            if self.action_t > self.action_def(&self.action.clone()).length + 1e-8 {
                if self.action == "takeoff" { self.play("fly"); return; }
                self.action.clear();
            }
        }
        if self.action == "regrip" { self.pose(); return; }
        self.gait(dt, Some(posed_world));
        let paced = self.gait_freq.min(self.freq(&self.profile.clone()));
        if self.clip == "crawl" {
            self.otime = IDLE_LOOP * if !self.legs.is_empty() { self.gait_clock } else { self.slither_phase };
            self.tail_clock += dt * 2.0 * if !self.legs.is_empty() { paced } else { self.slither_rate() };
        } else {
            let idle_w = clamp(1.0 - self.speed.abs() / self.walk_speed.max(0.01) * 1.5, 0.0, 1.0);
            let rate = if !self.legs.is_empty() { paced * IDLE_LOOP } else { 1.0 };
            self.otime += dt * (rate + (1.0 - rate) * idle_w);
            self.tail_clock += dt * 2.0 * (rate + (1.0 - rate) * idle_w) / IDLE_LOOP;
        }
        self.pose();
    }

    fn turn_limit(&self, cap: f64, factor: f64) -> f64 {
        let reach = (0.5 * self.rig.body_len).max(0.05);
        let rate = clamp(factor * self.leg_len / reach, 0.3, cap);
        match self.sideways_speed_limit(None) { Some(s) => rate.min(s / reach), None => rate }
    }

    fn steer_path(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let here = [self.world.o[0], 0.0, self.world.o[2]];
        let look = (0.5 * self.rig.body_len).max(0.4 * self.leg_len).max(0.1);
        let last = path.len() - 1;
        while self.path_index < last && len(sub(path[self.path_index], here)) < look { self.path_index += 1; }
        let target = sub(path[self.path_index], here);
        let remaining = len(sub(path[last], here));
        let facing = self.world.b.mv(BACKV);
        let mut error = target[0].atan2(target[2]) - facing[0].atan2(facing[2]);
        error = (error + PI).rem_euclid(TAU) - PI;
        let limit = self.turn_limit(PATH_TURN_RATE, 1.5);
        self.target_turn = clamp(2.5 * error, -limit, limit);
        let mut slow = clamp(1.0 - error.abs() / 0.8, 0.1, 1.0);
        if self.path_index == last {
            slow *= clamp(remaining / look.max(0.01), 0.0, 1.0);
            if remaining < 0.05 * self.rig.body_len.max(0.2) { self.path_done = true; }
        }
        self.target_speed = if self.path_done { 0.0 } else { self.path_speed * slow };
    }

    /// Steer along recipe-space points (x, z) and stop at the end.
    pub fn follow_path(&mut self, points: &[(f64, f64)], base: &str) -> bool {
        if self.legs.is_empty() || !self.clips.iter().any(|c| c == base) || points.is_empty() { return false; }
        self.play(base);
        self.variant = format!("{base}_path");
        self.path = Some(points.iter().map(|&(x, z)| [x, 0.0, z]).collect());
        self.path_index = 0;
        self.path_speed = self.target_speed;
        self.path_done = false;
        true
    }

    pub fn motion_done(&self) -> bool {
        let settled = self.turn.abs() < 0.02 && self.speed.abs() < 0.02 && !self.legs.iter().any(|&si| self.st[si].swinging);
        if let Some(goal) = self.turn_goal { return (goal - self.turned).abs() < 0.1f64.to_radians() && settled; }
        if self.path.is_some() { return self.path_done && settled; }
        false
    }

    pub fn free_speed(&self, at: f64) -> f64 {
        if matches!(self.clip.as_str(), "bell_pulse" | "rim_retract") { return 0.0; }
        let rate = if is_swim(&self.clip) { water_motion(self.locomotion.as_deref().unwrap_or("")).map(|w| w.1).unwrap_or(0.8) }
            else if let Some((s, e)) = air_transition(&self.clip) {
                let m = smooth(clamp(at / AIR_TRANSITION_LENGTH, 0.0, 1.0));
                (1.0 - m) * air_motion(s).1 + m * air_motion(e).1
            } else { air_motion(&self.clip).1 };
        rate * self.rig.body_len
    }

    fn free_heading(&self, at: f64) -> f64 {
        if self.clip != "swim_turn" { return 0.0; }
        30f64.to_radians() * smooth(clamp(at / self.cycle_length(), 0.0, 1.0))
    }

    fn step_free(&mut self, dt: f64) {
        let a = self.motion_time;
        let b = a + dt;
        let mid = (a + b) * 0.5;
        let middle = self.motion_basis.mul(&rot(UPV, self.free_heading(mid)));
        let fin = self.motion_basis.mul(&rot(UPV, self.free_heading(b)));
        let v0 = scale(self.world.b.mv(BACKV), self.free_speed(a));
        let vm = scale(middle.mv(BACKV), self.free_speed(mid));
        let v1 = scale(fin.mv(BACKV), self.free_speed(b));
        self.world.o = add(self.world.o, scale(add(add(v0, scale(vm, 4.0)), v1), dt / 6.0));
        self.world.b = fin;
        self.speed = self.free_speed(b);
        self.motion_time = b;
    }

    pub fn slither_rate(&self) -> f64 {
        (1.25 * self.speed.abs() / self.slither_wave().0).max(if self.moving() { 0.25 } else { 0.0 })
    }

    fn out_of_reach(&self, si: usize, posed_world: Option<X>) -> bool {
        let Some(pw) = posed_world else { return false };
        let sole = pw.apply(self.contact(si));
        len(sub(sole, self.st[si].plant)) > CONTACT_SLIP * self.st[si].length
    }

    pub fn contact(&self, si: usize) -> V3 {
        let st = &self.st[si];
        let end = *st.bones.last().unwrap();
        if let Some(k) = st.knuckle_local { return self.g[end].apply(k); }
        match st.pivot {
            Some(p) if len2(p) > 0.0 => add(self.g[end].apply(p), sub(st.sole_local, p)),
            _ => self.g[end].apply(st.sole_local),
        }
    }

    fn gait(&mut self, dt: f64, posed_world: Option<X>) {
        if self.legs.is_empty() { self.slither_phase += self.slither_rate() * dt; return; }
        let previous_duty = self.duty;
        self.transition_step(dt);
        self.ease_step_rate(dt);
        let mv = self.moving();
        if mv { self.gait_clock += self.gait_freq * dt; }
        let duty = self.duty;
        let changing = mv && previous_duty != duty;
        for si in self.legs.clone() {
            let ph = (self.gait_clock + self.st[si].offset).rem_euclid(1.0);
            let prev = self.st[si].prev_phase;
            self.st[si].phase = ph; self.st[si].prev_phase = ph;
            if changing && self.st[si].swinging && prev >= previous_duty {
                let remaining = (1.0 - self.st[si].swing_t).max(1e-6);
                self.st[si].swing_dur = (1.0 - prev) / (self.gait_freq * remaining);
            }
            let crossed = (prev < previous_duty && ph >= duty) || (ph < prev && (prev < previous_duty || ph >= duty));
            if !self.st[si].swinging {
                let home = self.rest_footprint(si, 0.0);
                let drift = len(sub(self.st[si].plant, home));
                let mut lift = (mv && crossed) || (!mv && drift > 0.12 * self.leg_len && !self.neighbor_swinging(si));
                if mv && !lift && self.st[si].side != 0.0 && !self.neighbor_swinging(si) {
                    let width = self.stance_half_width();
                    let outward = scale(self.world.b.mv(RIGHTV), self.st[si].side);
                    lift = width.map_or(false, |w| dot(sub(home, self.st[si].plant), outward) > 0.75 * STANCE_SHARE * w);
                }
                if mv && !lift && !self.neighbor_swinging(si) { lift = self.out_of_reach(si, posed_world); }
                if lift {
                    let lh = self.lift_height();
                    let st = &mut self.st[si];
                    st.swinging = true;
                    st.swing_dur = if mv { (1.0 - duty) / self.gait_freq } else { 0.22 * self.leg_len.sqrt() };
                    if !mv && self.action == "walk_halt" { st.swing_dur = st.swing_dur.max(0.24); }
                    st.swing_t = if mv && crossed && ph >= duty { (ph - duty) / (1.0 - duty) - dt / st.swing_dur } else { 0.0 };
                    st.lift = st.plant;
                    st.lift_h = lh;
                }
            }
            if self.st[si].swinging {
                self.st[si].swing_t += dt / self.st[si].swing_dur;
                let s = if self.st[si].swing_t >= 1.0 - 1e-8 { 1.0 } else { self.st[si].swing_t.max(0.0) };
                let target = self.swing_foot(si, s, mv);
                if s >= 1.0 {
                    let st = &mut self.st[si];
                    st.swinging = false; st.plant = target; st.foot = target;
                }
            } else {
                self.st[si].foot = self.st[si].plant;
            }
            let freq = self.gait_freq;
            let st = &mut self.st[si];
            if st.swinging { st.stance_t = 0.0; }
            else if changing && ph < duty {
                if ph < prev || prev >= previous_duty { st.stance_t = ph / duty; }
                else {
                    let left = (duty - ph) / (previous_duty - prev).max(1e-6);
                    st.stance_t = 1.0 - (1.0 - st.stance_t) * left.min(1.0);
                }
            } else if mv { st.stance_t += dt * freq / duty.max(1e-6); }
        }
    }

    pub fn swing_foot(&mut self, si: usize, progress: f64, moving: bool) -> V3 {
        let mut ahead = (1.0 - self.st[si].swing_t) * self.st[si].swing_dur;
        if moving { ahead += 0.5 * self.duty / self.gait_freq; }
        let target = self.rest_footprint(si, ahead);
        let mut lift_phase = progress;
        if self.st[si].pad_roll_surface.is_some() {
            lift_phase = progress.powi(3) * (10.0 + progress * (-15.0 + 6.0 * progress));
            if self.humanoid && self.st[si].lengths.len() == 2 && matches!(self.profile.as_str(), "walk" | "run") {
                let pickup = (1.0 - self.run_weight()) * (1.0 - smooth((2.0 * progress).min(1.0)));
                lift_phase += pickup * (progress - lift_phase);
            }
        }
        let mut arc_height = (PI * lift_phase).sin();
        if self.st[si].knuckle_level.is_some() { arc_height *= arc_height; }
        let st = &mut self.st[si];
        st.foot = add(lerp3(st.lift, target, smooth(progress)), scale(UPV, st.lift_h * arc_height));
        target
    }

    pub fn gait_bob(&self) -> f64 {
        let planted: Vec<f64> = self.legs.iter().filter(|&&si| !self.st[si].swinging).map(|&si| (PI * clamp(self.st[si].stance_t, 0.0, 1.0)).sin()).collect();
        let l = self.leg_len;
        let bob = |duty: f64| -> f64 {
            if duty >= 0.5 { return if planted.is_empty() { 0.0 } else { 0.05 * l * (planted.iter().sum::<f64>() / planted.len() as f64 - 2.0 / PI) }; }
            if !planted.is_empty() { return -0.05 * l * planted.iter().sum::<f64>().min(1.0); }
            0.05 * l * self.legs.iter().map(|&si| (PI * clamp(self.st[si].swing_t, 0.0, 1.0)).sin()).fold(f64::INFINITY, f64::min)
        };
        let k = self.rig.style.bob;
        if self.run_progress > 0.0 && self.run_progress < 1.0 {
            let w = self.run_weight();
            return k * ((1.0 - w) * bob(self.duty_of("walk")) + w * bob(self.duty_of("run")));
        }
        k * bob(self.duty)
    }

    fn neighbor_swinging(&self, si: usize) -> bool {
        let uid = &self.limb(si).uid;
        if self.legs.iter().any(|&o| o != si && self.st[o].swinging && &self.limb(o).uid == uid) { return true; }
        self.legs.iter().filter(|&&o| self.st[o].swinging).count() >= 1.max(self.legs.len() / 2)
    }

    pub fn rest_footprint(&self, si: usize, ahead: f64) -> V3 {
        let fb = self.world.b.mul(&rot(UPV, self.turn * ahead));
        let fo = add(self.world.o, scale(self.world.b.mv(self.move_dir), self.speed * ahead));
        self.ground_at(add(fb.mv(self.home(si)), fo))
    }

    fn knuckle_wrist_z(st: &St, shoulder_y: f64, ang: f64) -> f64 {
        let (shoulder, elbow, wrist) = (st.rest_j[0], st.rest_j[1], st.rest_j[2]);
        let upper = sub(elbow, shoulder);
        let fore = rot(RIGHTV, ang).mul(&st.knuckle_level.unwrap_or(I3)).mv(sub(wrist, elbow));
        let rise = shoulder_y + st.sole_local[1] + fore[1];
        let across = wrist[0] - shoulder[0] - fore[0];
        let sweep = (len2(upper) - rise * rise - across * across).max(0.0).sqrt();
        let chord = unit(sub(wrist, shoulder));
        let bend = reject(upper, chord);
        fore[2] + sweep.copysign(bend[2])
    }

    pub fn home(&self, si: usize) -> V3 {
        let st = &self.st[si];
        let rj = &st.rest_j;
        let mut home = add(*rj.last().unwrap(), st.sole_local);
        let mut speed = if self.setup_done { self.walk_speed } else { 0.0 };
        let center_sole = st.stance_ankles.is_some() && matches!(self.profile.as_str(), "walk" | "run");
        if center_sole && self.profile == "run" { speed = speed.min(self.run_speed); }
        let weight = if speed != 0.0 { clamp(self.speed.abs() / speed.max(1e-6), 0.0, 1.0) } else { 0.0 };
        let mut centered = rj.last().unwrap()[2] - rj[0][2];
        if st.knuckle_level.is_some() && st.lengths.len() == 2 {
            let gait = if self.profile == "run" { self.run_settle } else { self.walk_settle };
            let settle = lerp(self.stand_settle, gait, weight);
            let hub = self.rest[self.rig.spine[self.rig.hub]];
            let pitch = 0.05 * clamp(self.speed / speed.max(0.01), -1.0, 2.0) * self.move_dir[2];
            let shoulder_y = rj[0][1] - settle - pitch * (rj[0][2] - hub[2]);
            home[2] += Self::knuckle_wrist_z(st, shoulder_y, 0.0) - centered;
            return home;
        }
        if center_sole {
            let run_center = st.sole_local[2];
            let walk_center = self.limb(si).walk_sole_z.unwrap_or(0.0);
            centered += walk_center + self.run_weight() * (run_center - walk_center);
        }
        home[2] -= weight * centered;
        home[2] += weight * st.footprint_shift;
        home
    }

    // -------------------------------------------------------------- tracks
    pub fn track(&self, name: &str) -> f64 {
        let overlay = self.overlay.as_ref().and_then(|o| o.get(name)).map(|k| Self::eval_keys(k, self.cycle_phase())).unwrap_or(0.0);
        if self.action.is_empty() { return overlay; }
        let Some(keys) = self.action_def(&self.action).tracks.get(name) else { return overlay };
        overlay + Self::eval_keys(keys, self.action_t)
    }

    /// True when the current overlay or action authors this track.
    pub fn has_track(&self, name: &str) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.contains_key(name))
            || (!self.action.is_empty() && self.action_def(&self.action).tracks.contains_key(name))
    }

    /// True when a recipe-authored clip (`motion.clips`: a loop overlay or a
    /// custom action) keys this track. Built-in actions don't count.
    pub fn recipe_authors(&self, name: &str) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.contains_key(name))
            || (!self.action.is_empty() && self.custom.get(&self.action).is_some_and(|a| a.tracks.contains_key(name)))
    }

    /// A per-limb authored channel (`KEY.channel` for one limb, `UID.channel`
    /// for every limb of that uid), or None when the clip doesn't author it.
    pub fn limb_track(&self, si: usize, channel: &str) -> Option<f64> {
        let l = self.limb(si);
        [format!("{}.{channel}", l.key), format!("{}.{channel}", l.uid)].into_iter().find(|n| self.has_track(n)).map(|n| self.track(&n))
    }

    /// The authored hand target of a limb and its weight: `KEY.hand` keys are
    /// [t, x, y, z] from the limb root in limb lengths, in its parent's frame,
    /// x outward toward the limb's side, y up, z forward.
    pub fn authored_hand(&self, si: usize) -> Option<(V3, f64)> {
        let (x, y, z) = (self.limb_track(si, "hand.x"), self.limb_track(si, "hand.y"), self.limb_track(si, "hand.z"));
        if x.is_none() && y.is_none() && z.is_none() { return None; }
        let st = &self.st[si];
        let side = if st.side < 0.0 { -1.0 } else { 1.0 };
        let local = scale([side * x.unwrap_or(0.0), y.unwrap_or(0.0), z.unwrap_or(0.0)], st.length);
        let gp = self.g[self.limb(si).parent_bone];
        let weight = clamp(self.limb_track(si, "weight").unwrap_or(1.0), 0.0, 1.0);
        Some((add(self.hip_now(si), gp.b.mv(local)), weight))
    }

    /// The action named (a recipe-authored action first, then the built-ins).
    pub fn action_def(&self, name: &str) -> &Action { self.custom.get(name).unwrap_or_else(|| &actions()[name]) }

    /// Phase 0..1 through the current loop (gait stride, slither wave or free cycle).
    pub fn cycle_phase(&self) -> f64 {
        if is_free(&self.clip) { return (self.motion_time / self.cycle_length()).rem_euclid(1.0); }
        if self.legs.is_empty() { return self.slither_phase.rem_euclid(1.0); }
        self.gait_clock.rem_euclid(1.0)
    }

    fn eval_keys(keys: &[(f64, f64)], t: f64) -> f64 {
        if keys.is_empty() { return 0.0; }
        if t <= keys[0].0 { return keys[0].1; }
        for i in 1..keys.len() {
            if t <= keys[i].0 {
                let (a, b) = (keys[i - 1], keys[i]);
                let f = smooth((t - a.0) / (b.0 - a.0).max(1e-4));
                return a.1 + (b.1 - a.1) * f;
            }
        }
        keys[keys.len() - 1].1
    }

    pub fn single_leg_hop(&self, si: usize) -> (f64, f64) {
        let st = &self.st[si];
        let length = st.length;
        let hip = sub(st.rest_j[0], scale(UPV, self.walk_settle));
        let ankle = sub(self.world.inv().apply(st.foot), st.sole_local);
        let offset = sub(hip, ankle);
        let reach = 0.975 * st.reach;
        let vertical = (reach * reach - offset[0] * offset[0] - offset[2] * offset[2]).max(0.0).sqrt();
        let extension = (0.10 * length).min((vertical - offset[1]).max(0.0));
        let (preload, absorption) = (0.14 * length, 0.12 * length);
        let (release, contact) = (16.0 / 30.0, 32.0 / 30.0);
        let apex = 0.30 * length;
        let speed = 4.0 * apex / (contact - release);
        let push = 2.0 * (preload + extension) / speed;
        let catch = 2.0 * (absorption + extension) / speed;
        let t = self.action_t;
        if t < release - push { return (-preload * smooth((t / (0.35f64).min(release - push)).min(1.0)), 0.0); }
        if t <= release { let phase = (t - release + push) / push; return (-preload + (preload + extension) * phase * phase, 0.0); }
        if t < contact {
            let phase = (t - release) / (contact - release);
            let flight = 4.0 * apex * phase * (1.0 - phase);
            let tuck = 0.18 * length * (PI * phase).sin().powi(2);
            return (extension + flight, flight + tuck);
        }
        if t < contact + catch { let phase = (t - contact) / catch; return (-absorption + (absorption + extension) * (1.0 - phase).powi(2), 0.0); }
        let recovery = clamp((t - contact - catch) / 0.23, 0.0, 1.0);
        (-absorption * (1.0 - smooth(recovery)), 0.0)
    }

    pub fn osc(&self, n: f64, phase: f64) -> f64 { (TAU * n * self.otime / IDLE_LOOP + phase).sin() }

    fn compute_spine_progress(&self) -> HashMap<usize, f64> {
        let bones = &self.rig.spine;
        let mut d = vec![0.0];
        for w in bones.windows(2) { d.push(d.last().unwrap() + len(sub(self.rest[w[1]], self.rest[w[0]]))); }
        let total = d.last().copied().unwrap_or(0.0).max(1e-4);
        bones.iter().zip(&d).map(|(&b, &x)| (b, x / total)).collect()
    }
}

#[derive(Clone, Debug)]
pub enum Variant { Turn(f64), Direction(String, V3), Curve(String, f64), CurveDir(String, V3, f64) }
