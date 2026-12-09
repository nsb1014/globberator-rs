//! Secondary motion: spring follow-through on bone chains (tails, ears, any
//! part with a chain). Each bone's tip is a damped particle on a sphere around
//! its joint. It springs toward the posed (target) direction, feels the
//! joint's acceleration as inertia and the air as drag at the clip's travel
//! speed. The deviation is written back as a local rotation, root to tip, so
//! motion whips down the chain. Clips loop, so the simulation runs several
//! cycles until it settles into the loop.
use crate::pose::Poser;
use gb_core::{json as j, math::*};
use serde_json::{json, Value};
use std::f64::consts::TAU;

#[derive(Clone, Debug)]
pub struct DynParams {
    /// Natural frequency (Hz) of the tip bone; the root is stiffer by `stiffen`.
    pub freq: f64,
    /// Damping ratio (0.2 lively .. 1 critically damped).
    pub damping: f64,
    /// How strongly joint acceleration swings the chain (1 = physical).
    pub inertia: f64,
    /// Air drag per second against the particle's world velocity (includes travel).
    pub drag: f64,
    /// Root frequency = freq * (1 + stiffen).
    pub stiffen: f64,
    /// Largest deviation from the posed direction, degrees.
    pub max_deg: f64,
    /// Constant downward acceleration in units/s^2 (sag), usually 0: the pose already hangs.
    pub gravity: f64,
}

impl DynParams {
    pub fn tail() -> Self { DynParams { freq: 1.2, damping: 0.75, inertia: 0.6, drag: 1.0, stiffen: 1.0, max_deg: 10.0, gravity: 0.0 } }
    pub fn appendage() -> Self { DynParams { freq: 3.5, damping: 0.5, inertia: 0.8, drag: 0.4, stiffen: 1.0, max_deg: 15.0, gravity: 0.0 } }
    /// Defaults overridden by a recipe object ({freq, damping, inertia, drag, stiffen, maxDeg, gravity}).
    pub fn from(base: DynParams, v: &Value) -> Self {
        DynParams {
            freq: j::f(v, "freq", base.freq).max(0.05), damping: j::f(v, "damping", base.damping).max(0.0),
            inertia: j::f(v, "inertia", base.inertia), drag: j::f(v, "drag", base.drag).max(0.0),
            stiffen: j::f(v, "stiffen", base.stiffen).max(0.0), max_deg: j::f(v, "maxDeg", base.max_deg), gravity: j::f(v, "gravity", base.gravity),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({"freq": self.freq, "damping": self.damping, "inertia": self.inertia, "drag": self.drag, "stiffen": self.stiffen, "maxDeg": self.max_deg, "gravity": self.gravity})
    }
}

/// A chain of bones; `ends[k]` is the child joint's offset in bone k's frame.
#[derive(Clone, Debug)]
pub struct Chain { pub name: String, pub bones: Vec<usize>, pub ends: Vec<V3>, pub params: DynParams }

/// Apply follow-through to cyclic frames (`quats[i]` local rotations, `root_t[i]`
/// the root bone's translation; frame n duplicates frame 0). `travel` is the
/// creature's forward speed (+z), for drag. Returns per-chain peak deviation (deg).
pub fn simulate(poser: &Poser, root: usize, quats: &mut [Vec<Quat>], root_t: &[V3], chains: &[Chain], fps: f64, travel: f64) -> Vec<(String, f64)> {
    let trans: Vec<Vec<V3>> = root_t.iter().map(|t| { let mut v = poser.rest_local.clone(); v[root] = *t; v }).collect();
    simulate_frames(poser, quats, &trans, chains, fps, travel)
}

/// As `simulate`, with every bone's local translation given per frame.
pub fn simulate_frames(poser: &Poser, quats: &mut [Vec<Quat>], trans: &[Vec<V3>], chains: &[Chain], fps: f64, travel: f64) -> Vec<(String, f64)> {
    let n = quats.len() - 1;
    let mut peaks = vec![];
    if n < 2 { return peaks; }
    let dt = 1.0 / fps;
    let mut p = poser.clone();
    let mut world = |quats: &[Vec<Quat>], i: usize| -> (Vec<Quat>, Vec<V3>) {
        p.q.clone_from(&quats[i]);
        p.t.clone_from(&trans[i]);
        p.world_all()
    };
    for ch in chains {
        let mut peak = 0f64;
        let nb = ch.bones.len();
        for (k, &b) in ch.bones.iter().enumerate() {
            let end = ch.ends[k];
            let l = len(end);
            if l < 1e-9 { continue; }
            let parent = poser.parent[b];
            // Posed target and joint motion for this bone (parents already simulated).
            let mut qp = vec![QID; n];
            let mut jp = vec![[0.0; 3]; n];
            let mut xt = vec![[0.0; 3]; n];
            for i in 0..n {
                let (wq, wp) = world(quats, i);
                qp[i] = parent.map_or(QID, |pp| wq[pp]);
                jp[i] = wp[b];
                xt[i] = quat_rotate(quat_mul(qp[i], quats[i][b]), end);
            }
            let vel = |a: &[V3], i: usize| scale(sub(a[(i + 1) % n], a[(i + n - 1) % n]), 0.5 / dt);
            let acc = |a: &[V3], i: usize| scale(add(sub(a[(i + 1) % n], scale(a[i], 2.0)), a[(i + n - 1) % n]), 1.0 / (dt * dt));
            let frac = if nb > 1 { k as f64 / (nb - 1) as f64 } else { 1.0 };
            let w = TAU * ch.params.freq * (1.0 + ch.params.stiffen * (1.0 - frac));
            let z = ch.params.damping;
            let air = [0.0, 0.0, travel];
            let (mut x, mut v) = (xt[0], [0.0; 3]);
            let mut out = vec![[0.0; 3]; n];
            let subs = 8;
            let h = dt / subs as f64;
            for cycle in 0..8 {
                for i in 0..n {
                    let (vt, aj, vj) = (vel(&xt, i), acc(&jp, i), vel(&jp, i));
                    for _ in 0..subs {
                        let spring = scale(sub(xt[i], x), w * w);
                        let damp = scale(sub(v, vt), -2.0 * z * w);
                        let inertia = scale(aj, -ch.params.inertia);
                        let drag = scale(add(add(v, vj), air), -ch.params.drag);
                        let a = add(add(add(spring, damp), add(inertia, drag)), [0.0, -ch.params.gravity, 0.0]);
                        v = add(v, scale(a, h));
                        x = add(x, scale(v, h));
                        // Stay on the sphere: keep the bone length.
                        let d = norm(x);
                        x = scale(d, l);
                        v = sub(v, scale(d, dot(v, d)));
                    }
                    if cycle == 7 { out[i] = x; }
                }
            }
            for i in 0..n {
                let (dt_, dx) = (norm(xt[i]), norm(out[i]));
                let mut ang = dot(dt_, dx).clamp(-1.0, 1.0).acos();
                let axis = cross(dt_, dx);
                if len(axis) < 1e-12 || ang < 1e-9 { continue; }
                ang = ang.min(ch.params.max_deg * D2R);
                peak = peak.max(ang / D2R);
                let qdev = quat_axis_angle(norm(axis), ang);
                let qw = quat_mul(qdev, quat_mul(qp[i], quats[i][b]));
                quats[i][b] = quat_mul(quat_conj(qp[i]), qw);
            }
            let first = quats[0][b];
            quats[n][b] = first;
        }
        peaks.push((ch.name.clone(), peak));
    }
    peaks
}
