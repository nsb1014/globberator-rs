//! Posing: body, spine, free motion (swim, fly, bell), wings, slither and parts.
use super::animator::*;
use super::m3::*;
use gb_core::math::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

fn paddle_rotation(phase: f64, side: f64, amount: f64) -> M3 {
    let sweep = 0.46 * phase.sin() + 0.08 * (2.0 * phase).sin();
    let recover = 0.25 * phase.cos();
    euler(amount * recover, side * amount * sweep, side * amount * 0.6 * recover)
}

fn wing_rotation(mode: &str, phase: f64, side: f64) -> M3 {
    if mode == "glide" { return euler(0.025 * phase.sin(), side * -0.16, side * (0.08 + 0.025 * phase.sin())); }
    let stroke = 0.66 * phase.sin() + 0.11 * (2.0 * phase).sin();
    euler(0.13 * phase.cos(), 0.14 * side * phase.cos(), side * stroke)
}

fn air_trim(mode: &str, phase: f64, height: f64) -> (f64, f64) {
    if mode == "fly" { return (-0.035 + 0.045 * (phase - 0.5).sin(), 0.11 * height * (phase - 0.65).sin()); }
    (0.06 + 0.024 * phase.sin(), 0.04 * height * phase.cos())
}

fn soft_limit(x: f64, limit: f64) -> f64 {
    let knee = 0.6 * limit;
    if x <= knee { return x; }
    knee + (limit - knee) * ((x - knee) / (limit - knee).max(1e-9)).tanh()
}

impl Animator {
    pub fn rest_rel(&self, i: usize) -> V3 {
        let p = self.parents[i];
        if p >= 0 { sub(self.rest[i], self.rest[p as usize]) } else { self.rest[i] }
    }
    pub fn carry(&self, i: usize, r: Option<M3>) -> X {
        let p = self.parents[i];
        let gp = if p >= 0 { self.g[p as usize] } else { X::default() };
        X::new(match r { Some(r) => gp.b.mul(&r), None => gp.b }, gp.apply(self.rest_rel(i)))
    }
    pub fn set(&mut self, i: usize, x: X) { self.g[i] = x; self.flag[i] = true; }

    fn axial_angle(progress: f64, phase: f64) -> f64 {
        let aft = 1.0 - progress;
        (0.045 + 0.42 * aft.min(1.2).powf(1.4)) * (phase - 2.8 * aft).sin()
    }

    pub fn pose_chain(&mut self, si: usize, rotations: &[Option<M3>], root_shift: Option<V3>) {
        let pb = self.limb(si).parent_bone;
        let gp = self.g[pb];
        let bones = self.st[si].bones.clone();
        for (k, &bone) in bones.iter().enumerate() {
            let mut posed = self.carry(bone, rotations.get(k).copied().flatten());
            if k == 0 { if let Some(s) = root_shift { posed.o = add(posed.o, gp.b.mv(s)); } }
            if k > 0 && k < bones.len() - 1 {
                let previous = self.g[bones[k - 1]].o;
                let rj = &self.st[si].rest_j;
                let outgoing = posed.b.mv(sub(rj[k + 1], rj[k]));
                if let Some(c) = self.limit_bend(si, k, sub(posed.o, previous), outgoing, &gp) { posed.b = c.mul(&posed.b); }
            }
            self.set(bone, posed);
        }
        self.pose_joint_support(si);
    }

    pub fn pose_joint_support(&mut self, si: usize) {
        let bones = self.st[si].bones.clone();
        let sup = self.limb(si).joint_support.clone();
        for (k, &bone) in sup.iter().enumerate() {
            let k = k + 1;
            let m = mix(&self.g[bones[k - 1]].b, &self.g[bones[k]].b, 0.5);
            let o = self.g[bones[k]].o;
            self.set(bone, X::new(m, o));
        }
    }

    pub fn hinge_delta(st: &St, joint: usize, amount: f64, axis: V3) -> M3 {
        let jj = &st.rest_j;
        if joint < jj.len() - 1 {
            let incoming = unit(sub(jj[joint], jj[joint - 1]));
            let outgoing = unit(sub(jj[joint + 1], jj[joint]));
            let hinge = cross(incoming, outgoing);
            if len2(hinge) > 1e-8 {
                let bend = angle(incoming, outgoing);
                return rot(hinge, clamp(amount, -0.65 * bend, (2.3 - bend).max(0.0)));
            }
        }
        rot(axis, amount)
    }

    /// Local rotations bending each inner joint to its bend in `state`.
    pub fn state_rotations(&self, si: usize, state: &str) -> Option<Vec<Option<M3>>> {
        let l = self.limb(si);
        let bends = l.states.get(state)?;
        let n = self.st[si].bones.len();
        if bends.iter().all(|b| b.is_none()) { return None; }
        let rj = &self.st[si].rest_j;
        let mut out = vec![None; n];
        for (k0, bend) in bends.iter().enumerate() {
            let k = k0 + 1;
            let Some(bend) = bend else { continue };
            if k >= rj.len() - 1 { continue; }
            let (incoming, outgoing) = (sub(rj[k], rj[k - 1]), sub(rj[k + 1], rj[k]));
            let mut axis = cross(incoming, outgoing);
            if len2(axis) < 1e-12 {
                match self.st[si].bend_ref.get(k - 1).copied().flatten() { Some(a) => axis = a, None => continue }
            }
            out[k] = Some(rot(unit(axis), bend.to_radians() - angle(incoming, outgoing)));
        }
        Some(out)
    }

    fn wing_chain(&self, si: usize, mode: &str, phase: f64, side: f64) -> Vec<Option<M3>> {
        let st = &self.st[si];
        let mut shoulder = wing_rotation(mode, phase, side);
        if mode == "fly" {
            if let Some(sweep) = st.flight_sweep {
                let down = 0.5 * (1.0 - phase.sin());
                shoulder = rot(BACKV, side * st.flight_lift * down * down).mul(&rot(UPV, -side * sweep)).mul(&shoulder);
            }
        }
        let mut rotations = vec![Some(shoulder)];
        let strength = if mode == "glide" { 0.018 } else { 0.31 };
        for k in 1..st.bones.len() {
            let lag = phase - (0.45 * k as f64).min(1.6);
            rotations.push(Some(Self::hinge_delta(st, k, -strength * lag.sin() / k as f64, scale(BACKV, side))));
        }
        rotations
    }

    /// Local rotations folding a wing chain flat against the flank (cached).
    pub fn wing_fold(&mut self, si: usize) -> Vec<M3> {
        if let Some(f) = &self.st[si].fold { return f.clone(); }
        let l = self.limb(si).clone();
        if l.membrane_guides {
            if let Some(folded) = self.state_rotations(si, "stowed") {
                let mut rotations: Vec<M3> = folded.iter().map(|r| r.unwrap_or(I3)).collect();
                if l.finger_guides {
                    let upper = sub(self.st[si].rest_j[1], self.st[si].rest_j[0]);
                    let side = if self.st[si].side == 0.0 { 1.0 } else { self.st[si].side };
                    let heading = (side * upper[0]).atan2(-upper[2]);
                    let sweep = rot(UPV, side * (heading - 30f64.to_radians()));
                    rotations[0] = rot(BACKV, -side * 16f64.to_radians()).mul(&sweep);
                }
                self.st[si].fold = Some(rotations.clone());
                return rotations;
            }
        }
        let jj = self.st[si].rest_j.clone();
        let lengths = self.st[si].lengths.clone();
        let n = jj.len();
        let mut radii: Vec<f64> = l.radii.clone();
        radii.resize(n.max(radii.len()), 0.0);
        let side = if self.st[si].side != 0.0 { self.st[si].side } else if jj[n - 1][0] >= jj[0][0] { 1.0 } else { -1.0 };
        let hub = self.rest[self.rig.spine[self.rig.hub]];
        let (width, height) = (self.rig.body_w.max(1e-3), self.rig.body_h.max(1e-3));
        let level = clamp((jj[0][1] - hub[1]) / height, -1.0, 1.0);
        let surface = [side * width * (1.0 - level * level).sqrt(), jj[0][1], jj[0][2]];
        let mut normal = [surface[0] / (width * width), (surface[1] - hub[1]) / (height * height), 0.0];
        normal = if len2(normal) > 1e-12 { unit(normal) } else { [side, 0.0, 0.0] };
        let up = scale([-normal[1], normal[0], 0.0], side);
        let mut out = vec![dot(sub(jj[0], surface), normal)];
        for k in 1..n {
            let floor = radii[0] + radii[k];
            out.push(if k == 1 { floor.max(out[0]) } else { floor.max(out[k - 2] + radii[k - 2] + radii[k]) });
        }
        let zigzag = |first: f64, axis: V3| -> Vec<V3> {
            let mut along = vec![dot(sub(jj[0], surface), axis)];
            for k in 1..n {
                let rise = (lengths[k - 1].powi(2) - (out[k] - out[k - 1]).powi(2)).max((0.3 * lengths[k - 1]).powi(2)).sqrt();
                along.push(along.last().unwrap() + rise * first * if (k - 1) % 2 == 0 { 1.0 } else { -1.0 });
            }
            out.iter().zip(&along).map(|(o, a)| add(add(surface, scale(normal, *o)), scale(axis, *a))).collect()
        };
        let crouch = actions().values().flat_map(|a| a.tracks.get("crouch").cloned().unwrap_or_else(|| vec![(0.0, 0.0)])).map(|k| k.1).fold(f64::NEG_INFINITY, f64::max);
        let lowest = crouch * self.leg_len.max(self.rig.body_h) + self.stand_settle.max(self.walk_settle).max(self.run_settle).max(0.0);
        let thirty = 30f64.to_radians();
        let mut points = zigzag(-1.0, add(scale(up, thirty.cos()), scale(BACKV, thirty.sin())));
        let length = self.st[si].length;
        if points.iter().zip(&radii).map(|(p, r)| p[1] - r).fold(f64::INFINITY, f64::min) - lowest < 0.02 * length { points = zigzag(1.0, up); }
        points[0] = jj[0];
        let frame = |u: V3, c: V3| M3::from_cols(u, c, cross(u, c));
        let mut rotations = vec![];
        let mut previous = I3;
        let mut incoming: Option<V3> = None;
        let mut folded_tip = ZERO;
        let nb = self.st[si].bones.len();
        for k in 0..nb {
            if k >= n - 1 { rotations.push(I3); continue; }
            let u_rest = unit(sub(jj[k + 1], jj[k]));
            let mut u_fold = unit(sub(points[k + 1], points[k]));
            if let Some(inc) = incoming {
                if let Some(c) = self.limit_bend(si, k, inc, u_fold, &X::default()) { u_fold = c.mv(u_fold); }
            }
            incoming = Some(u_fold);
            folded_tip = add(folded_tip, scale(u_fold, lengths[k]));
            let c_rest = add(neg(BACKV), scale(u_rest, u_rest[2]));
            let c_fold = add(neg(BACKV), scale(u_fold, u_fold[2]));
            let basis = if len2(c_rest) < 1e-8 || len2(c_fold) < 1e-8 { arc(previous.mv(u_rest), u_fold).mul(&previous) }
                else { frame(u_fold, unit(c_fold)).mul(&frame(u_rest, unit(c_rest)).t()) };
            rotations.push(previous.t().mul(&basis));
            previous = basis;
        }
        let lateral = side * folded_tip[0];
        let transverse = hypot2(lateral, folded_tip[1]);
        let available = width + 2.0 * radii[0] - side * jj[0][0];
        if lateral > available && transverse > 1e-6 {
            let a = clamp(available / transverse, -1.0, 1.0).acos() - folded_tip[1].atan2(lateral);
            rotations[0] = rot(BACKV, side * clamp(a, 0.0, PI / 4.0)).mul(&rotations[0]);
        }
        self.st[si].fold = Some(rotations.clone());
        rotations
    }

    fn wing_points(&self, si: usize, rotations: &[M3]) -> Vec<V3> {
        let parent = self.limb(si).parent_bone;
        let gp = self.g[parent];
        let jj = &self.st[si].rest_j;
        let mut basis = gp.b;
        let mut point = gp.apply(sub(jj[0], self.rest[parent]));
        let mut pts = vec![point];
        for k in 0..jj.len() - 1 {
            basis = basis.mul(&rotations[k]);
            point = add(point, basis.mv(sub(jj[k + 1], jj[k])));
            pts.push(point);
        }
        pts
    }

    fn wing_clearance(&self, si: usize, rotations: &[M3]) -> f64 {
        let mut radii = self.limb(si).radii.clone();
        radii.resize(radii.len() + self.st[si].rest_j.len(), 0.0);
        self.wing_points(si, rotations).iter().zip(&radii).map(|(p, r)| self.world.apply(*p)[1] - self.ground_at(self.world.apply(*p))[1] - r).fold(f64::INFINITY, f64::min)
    }

    fn wing_drop_limit(&self, si: usize, stroke: &dyn Fn(f64) -> Vec<M3>, most: f64) -> f64 {
        let margin = 0.02 * self.st[si].length;
        if self.wing_clearance(si, &stroke(0.0)) <= margin { return 0.0; }
        if self.wing_clearance(si, &stroke(-most)) >= margin { return most; }
        let (mut low, mut high) = (0.0, most);
        for _ in 0..12 {
            let mid = 0.5 * (low + high);
            if self.wing_clearance(si, &stroke(-mid)) >= margin { low = mid } else { high = mid }
        }
        low
    }

    fn pose_ground_wing(&mut self, si: usize, moving: f64, idle_w: f64) {
        let side = if self.st[si].side == 0.0 { 1.0 } else { self.st[si].side };
        let nb = self.st[si].bones.len();
        let settle = 0.02 * self.osc(1.0, 0.2) * idle_w + 0.03 * (TAU * self.gait_clock).sin() * moving;
        let folds = !self.limb(si).has_states || self.state_rotations(si, if moving > 0.5 { "move" } else { "stand" }).is_some();
        let rest = if folds { self.wing_fold(si) } else { vec![I3; nb] };
        let mut rotations: Vec<M3> = rest.iter().enumerate().map(|(k, r)| if k == 0 { rot(BACKV, side * settle).mul(r) } else { *r }).collect();
        let spread = clamp(self.track("flap"), 0.0, 1.0);
        if spread > 0.0 {
            let stroke = move |a: f64| -> Vec<M3> { (0..nb).map(|k| rot(BACKV, side * a / (1.0 + 2.0 * k as f64))).collect() };
            let mut beat = spread * 0.65 * (self.time * 9.0).sin();
            if beat < 0.0 { beat = -soft_limit(-beat, self.wing_drop_limit(si, &stroke, 0.65)); }
            let s = stroke(beat);
            rotations = rotations.iter().zip(&s).map(|(f, s)| mix(f, s, spread)).collect();
        }
        let r: Vec<Option<M3>> = rotations.into_iter().map(Some).collect();
        self.pose_chain(si, &r, None);
    }

    fn air_height(&mut self) -> f64 {
        if let Some(h) = self.air_height { return h; }
        self.air_height = Some(0.0);
        let (clip, at, flags) = (self.clip.clone(), self.motion_time, self.flag.clone());
        let wings: Vec<usize> = self.apps.iter().copied().filter(|&si| self.limb(si).role == "wing").collect();
        let span = if wings.is_empty() { self.rig.body_len } else { wings.iter().map(|&si| 2.0 * self.st[si].rest_j.last().unwrap()[0].abs()).fold(0.0, f64::max) };
        let mut lowest = f64::INFINITY;
        for mode in ["fly", "glide"] {
            let length = air_motion(mode).0;
            self.clip = mode.into();
            for k in 0..32 {
                self.motion_time = length * k as f64 / 32.0;
                self.pose();
                let all: Vec<usize> = self.legs.iter().chain(&self.arms).chain(&self.apps).copied().collect();
                for si in all {
                    let mut radii = self.limb(si).radii.clone();
                    radii.resize(radii.len() + self.st[si].bones.len(), 0.0);
                    for (b, r) in self.st[si].bones.iter().zip(&radii) { lowest = lowest.min(self.g[*b].o[1] - r); }
                    let end = *self.st[si].bones.last().unwrap();
                    if self.limb(si).has_foot {
                        let surface = self.st[si].knuckle_local.unwrap_or(self.st[si].sole_local);
                        lowest = lowest.min(self.g[end].apply(surface)[1]);
                    }
                    let tip = self.g[end].apply(sub(*self.st[si].rest_j.last().unwrap(), self.rest[end]));
                    lowest = lowest.min(tip[1] - radii[self.st[si].rest_j.len() - 1]);
                }
                for &b in &self.rig.spine { lowest = lowest.min(self.g[b].o[1] - self.rig.body_h); }
            }
        }
        self.clip = clip; self.motion_time = at; self.flag = flags;
        let h = (0.02 * span - lowest).max(0.0);
        self.air_height = Some(h);
        h
    }

    fn air_modes(&self) -> ((&'static str, f64), (&'static str, f64), f64) {
        let (source, target, target_time, weight) = match air_transition(&self.clip) {
            Some((s, t)) => (s, t, self.motion_time - AIR_TRANSITION_LENGTH, smooth(clamp(self.motion_time / AIR_TRANSITION_LENGTH, 0.0, 1.0))),
            None => { let m: &'static str = if self.clip == "glide" { "glide" } else { "fly" }; (m, m, self.motion_time, 0.0) }
        };
        let k = self.rig.style.frequency;
        let pa = TAU * (self.motion_time / (air_motion(source).0 / k)).rem_euclid(1.0);
        let pb = TAU * (target_time / (air_motion(target).0 / k)).rem_euclid(1.0);
        ((source, pa), (target, pb), weight)
    }

    fn pose_free(&mut self) {
        if self.clip == "rim_retract" {
            let t = (self.motion_time / self.cycle_length()).min(1.0);
            let curl = if t < 0.22 { smooth(t / 0.22) } else { smooth((1.0 - t) / 0.78) };
            let rim = self.rig.bell_rim;
            for i in 1..self.rest.len() { let x = self.carry(i, if Some(i) == rim { Some(rot(BACKV, 0.8 * curl)) } else { None }); self.set(i, x); }
            return;
        }
        if self.clip == "bell_pulse" {
            let t = (self.motion_time / self.cycle_length()).rem_euclid(1.0);
            let compression = if t < 0.32 { smooth(t / 0.32) } else { smooth((1.0 - t) / 0.68) };
            let width = 1.0 - 0.16 * compression;
            let basis = M3::diag(width, 1.0 / (width * width), width);
            let center = self.rig.bell_center.unwrap_or(ZERO);
            let o = add(center, basis.mv(sub(self.rest[0], center)));
            self.set(0, X::new(basis, o));
            self.carry_unposed();
            return;
        }
        let swim = is_swim(&self.clip);
        let loco = self.locomotion.clone().unwrap_or_default();
        let (air_a, air_b, air_weight) = if swim { (("fly", 0.0), ("fly", 0.0), 0.0) } else { self.air_modes() };
        let phase = if swim { TAU * (self.motion_time / (water_motion(&loco).map(|w| w.0).unwrap_or(1.0) / self.rig.style.frequency)).rem_euclid(1.0) } else { air_a.1 };
        let axial = swim && loco != "paddling";
        let lateral = loco == "axial_lateral";
        let axis = if lateral { UPV } else { RIGHTV };
        let spine = self.rig.spine.clone();
        let hub = self.rig.hub;
        let center = spine[hub];
        let height = self.rig.body_h;
        let mut angles: HashMap<usize, f64> = HashMap::new();
        let mut basis;
        let mut lift;
        let mut pulse = 0.0;
        if axial {
            for (&bone, &progress) in &self.spine_progress { angles.insert(bone, Self::axial_angle(progress, phase)); }
            basis = rot(axis, angles[&center]);
            lift = if lateral { 0.0 } else { 0.11 * height * phase.sin() };
        } else if swim {
            (basis, lift) = match &self.fin_wave {
                Some(wave) => wave.body(phase),
                None => (rot(RIGHTV, 0.055 * phase.sin()), 0.09 * height * phase.cos()),
            };
        } else {
            let (pa, la) = air_trim(air_a.0, air_a.1, height);
            let (pb, lb) = air_trim(air_b.0, air_b.1, height);
            basis = rot(RIGHTV, (1.0 - air_weight) * pa + air_weight * pb);
            lift = (1.0 - air_weight) * la + air_weight * lb;
        }
        if self.clip == "swim_turn" {
            pulse = (PI * clamp(self.motion_time / self.cycle_length(), 0.0, 1.0)).sin().powi(2);
            basis = euler(0.0, 0.08 * pulse, -0.20 * pulse).mul(&basis);
        }
        if !swim { lift += self.air_height(); }
        self.set(center, X::new(basis, add(self.rest[center], scale(UPV, lift))));
        let order: Vec<usize> = spine[hub + 1..].iter().copied().chain(spine[..hub].iter().rev().copied()).collect();
        for bone in order {
            let r = if axial { Some(rot(axis, angles[&bone] - angles[&(self.parents[bone] as usize)])) } else { None };
            let x = self.carry(bone, r);
            self.set(bone, x);
        }
        let all: Vec<usize> = self.legs.iter().chain(&self.arms).chain(&self.apps).copied().collect();
        for si in all {
            let l = self.limb(si).clone();
            let nb = self.st[si].bones.len();
            let side = if self.st[si].side == 0.0 { 1.0 } else { self.st[si].side };
            let mut rotations: Vec<Option<M3>> = vec![];
            let mut root_shift = None;
            let wave = self.fin_wave.as_ref().filter(|_| swim)
                .and_then(|w| w.chain(&l.uid, phase, side));
            if let Some(chain) = wave {
                rotations = chain;
            } else if swim && l.role == "tail" && axial {
                let progress = self.spine_progress.get(&l.spine_bone).copied().unwrap_or(0.0);
                let mut previous = angles.get(&l.spine_bone).copied().unwrap_or(0.0);
                for k in 0..nb {
                    let lens = &self.st[si].lengths;
                    let distance: f64 = lens[..k.min(lens.len())].iter().sum::<f64>() + 0.5 * lens[k.min(nb.saturating_sub(2)).min(lens.len() - 1)];
                    let a = Self::axial_angle(progress - distance / self.rig.body_len.max(0.05), phase);
                    rotations.push(Some(rot(axis, clamp(a - previous, -0.32, 0.32))));
                    previous = a;
                }
            } else if swim && paddles(&l) {
                let mut stroke_phase = phase - 0.45 * (1.0 - self.st[si].u);
                let amount = if axial { 0.25 } else { 1.0 };
                if l.role == "leg" {
                    if side < 0.0 { stroke_phase += PI; }
                    rotations.push(Some(rot(RIGHTV, amount * 0.42 * stroke_phase.sin())));
                    for k in 1..nb { rotations.push(Some(Self::hinge_delta(&self.st[si], k, amount * 0.20 * stroke_phase.cos() / k as f64, RIGHTV))); }
                } else {
                    for k in 0..nb { rotations.push(Some(paddle_rotation(stroke_phase - 0.35 * k as f64, side, amount / (1.0 + 3.0 * k as f64)))); }
                }
            } else if !swim && l.role == "wing" {
                rotations = self.wing_chain(si, air_a.0, air_a.1, side);
                if air_weight > 0.0 {
                    let target = self.wing_chain(si, air_b.0, air_b.1, side);
                    rotations = rotations.iter().zip(&target).map(|(a, b)| Some(mix(&a.unwrap_or(I3), &b.unwrap_or(I3), air_weight))).collect();
                }
                if self.st[si].flight_sweep.is_some() {
                    let upper = unit(sub(self.st[si].rest_j[1], self.st[si].rest_j[0]));
                    let elevation = clamp(rotations[0].unwrap_or(I3).mv(upper)[1], -1.0, 1.0).asin();
                    let drop = (elevation - upper[1].asin()).min(0.0);
                    let rim = scale(neg(UPV), l.radii.first().copied().unwrap_or(0.0));
                    root_shift = Some(sub(rim, rot(BACKV, side * drop).mv(rim)));
                }
            } else if self.clip == "glide" && l.role == "leg" && membrane_glider(&self.rig) {
                let span = unit(sub(*self.st[si].rest_j.last().unwrap(), self.st[si].rest_j[0]));
                let leading = if self.st[si].u >= 0.5 { 0.5 } else { -0.5 };
                rotations = vec![Some(arc(span, unit([side, -0.12, leading])))];
                rotations.resize(nb, None);
            } else if !swim && (l.role == "leg" || l.role == "tail") {
                let tuck = if l.role == "leg" { 0.32 } else { -0.04 };
                let trim = (1.0 - air_weight) * (air_a.1 + 0.65).sin() + air_weight * (air_b.1 + 0.65).sin();
                rotations = vec![Some(rot(RIGHTV, tuck + 0.025 * trim))];
                rotations.resize(nb, None);
                if let Some(folded) = self.state_rotations(si, "air") { for k in 1..nb { rotations[k] = folded[k]; } }
            } else if swim && l.role == "wing" {
                if self.state_rotations(si, "water").is_some() { rotations = self.wing_fold(si).into_iter().map(Some).collect(); }
            } else {
                rotations = self.state_rotations(si, if swim { "water" } else { "air" }).unwrap_or_default();
            }
            self.pose_chain(si, &rotations, root_shift);
        }
        for pi in 0..self.rig.parts.len() {
            let p = self.rig.parts[pi].clone();
            let side = if p.mirrored { -1.0 } else { 1.0 };
            let mut rotation = None;
            if swim && p.cap == "paddle" {
                let mut r = paddle_rotation(phase - 0.45 * (1.0 - p.u), side, if axial { 0.25 } else { 1.0 });
                if self.clip == "swim_turn" { r = rot(BACKV, (if side > 0.0 { -0.14 } else { -0.06 }) * pulse).mul(&r); }
                rotation = Some(r);
            } else if swim && Self::stow_rotation(&p, "water").is_some() {
                rotation = Self::stow_rotation(&p, "water");
            } else if !swim && p.cap == "flap" {
                let mut r = wing_rotation(air_a.0, air_a.1, side);
                if air_weight > 0.0 { r = mix(&r, &wing_rotation(air_b.0, air_b.1, side), air_weight); }
                rotation = Some(r);
            }
            let x = self.carry(p.bone, rotation);
            self.set(p.bone, x);
            if swim {
                for hinge in &p.jaws {
                    if hinge.role != "fin" && hinge.role != "gill" { continue; }
                    let extent = if hinge.role == "fin" { 0.45 } else { 0.18 };
                    let fraction = extent * (0.5 - 0.5 * (phase - 0.45 * (1.0 - p.u)).cos());
                    let local = rot(hinge.axis, hinge.angle.to_radians() * fraction);
                    let x = self.carry(hinge.bone, Some(p.frame.mul(&local).mul(&p.frame_inv)));
                    self.set(hinge.bone, x);
                }
            }
        }
        self.carry_unposed();
    }

    pub fn carry_unposed(&mut self) {
        // The tip root is an extra child of the terminal. Carry it before
        // posing its hinge, in skeleton order, after the limb has been solved.
        let moving = if self.moving() { 1.0 } else { 0.0 };
        let mut tip_rotations = HashMap::new();
        for limb in &self.rig.limbs {
            let grasping = self.action == "grasp" && grasps(limb);
            let f = limb.tip_hinge_frame;
            for h in &limb.jaws {
                let amount = self.hinge_open(&h.role, moving, 1.0 - moving, limb.side, grasping);
                tip_rotations.insert(h.bone, f.mul(&rot(h.axis, h.angle.to_radians() * amount)).mul(&f.inv()));
            }
        }
        for i in 0..self.rest.len() {
            if !self.flag[i] { let x = self.carry(i, tip_rotations.get(&i).copied()); self.set(i, x); }
        }
    }

    fn pose_regrip(&mut self) {
        let hold = self.track("hold");
        let (release, lift) = (self.track("release"), self.track("lift_hand"));
        let mut shoulders: HashMap<usize, M3> = HashMap::new();
        let mut hinges: HashMap<usize, M3> = HashMap::new();
        for &si in &self.arms {
            let l = self.limb(si);
            if !grasps(l) { continue; }
            let opening = if self.st[si].side > 0.0 { release } else { 0.0 };
            if self.st[si].side > 0.0 { shoulders.insert(self.st[si].bones[0], rot(BACKV, 0.14 * lift)); }
            let f = l.tip_hinge_frame;
            for h in &l.jaws {
                let amount = if h.role == "digit" { 1.0 - opening } else { opening };
                hinges.insert(h.bone, f.mul(&rot(h.axis, h.angle.to_radians() * amount)).mul(&f.inv()));
            }
        }
        let grip = self.grip_pose.clone();
        for (bone, captured) in grip.iter().enumerate() {
            let parent = self.parents[bone];
            if parent < 0 { self.g[bone] = *captured; continue; }
            let parent = parent as usize;
            let mut local = grip[parent].inv().then(captured);
            if let Some(h) = hinges.get(&bone) { local.b = mix(&local.b, h, hold); }
            self.g[bone] = self.g[parent].then(&local);
            if let Some(s) = shoulders.get(&bone) { self.g[bone].b = s.mul(&self.g[bone].b); }
        }
    }

    pub fn pose(&mut self) {
        if self.action == "regrip" { self.pose_regrip(); return; }
        let n = self.rest.len();
        self.flag = vec![false; n];
        self.set(0, X::default());
        if is_free(&self.clip) { self.pose_free(); return; }
        let inv = self.world.inv();
        let moving = clamp(self.speed.abs() / self.walk_speed.max(0.01), 0.0, 1.5);
        let idle_w = clamp(1.0 - moving * 1.5, 0.0, 1.0);
        let spine = self.rig.spine.clone();
        let hub = self.rig.hub;
        let hub_bone = spine[hub];
        let mut off = ZERO;
        let (mut pitch, mut roll) = (0.0, 0.0);
        let legs = self.legs.clone();
        let (crouch0, jump, sole_lift);
        if self.action == "hop" && self.hop_from_plant {
            let (y, s) = self.single_leg_hop(legs[0]);
            off[1] = y; sole_lift = s; crouch0 = 0.0; jump = 0.0;
        } else {
            crouch0 = self.track("crouch") * self.leg_len.max(self.rig.body_h);
            jump = self.track("jump") * (self.leg_len * 0.6).max(self.rig.body_h * 0.8);
            sole_lift = 0.85 * jump;
        }
        let mut crouch = crouch0;
        let mut curve = None;
        if legs.is_empty() {
            crouch = crouch.min((spine.iter().map(|&b| self.rest[b][1]).fold(f64::INFINITY, f64::min) - self.rig.body_h).max(0.0));
            curve = Some(self.slither_curve());
        }
        if !legs.is_empty() {
            let (mut swinging, mut lateral) = (0, 0.0);
            for &si in &legs {
                if self.st[si].swinging { swinging += 1; lateral -= self.st[si].side * (PI * self.st[si].swing_t).sin(); }
            }
            let _ = swinging;
            if legs.len() == 1 {
                let s0 = &self.st[legs[0]];
                if s0.swinging { off[1] += (PI * clamp(s0.swing_t, 0.0, 1.0)).sin() * self.leg_len * 0.25; }
            } else if self.moving() {
                off[1] += self.gait_bob();
            }
            if legs.len() == 2 {
                let width = self.stance_half_width().unwrap_or(0.1 * self.leg_len);
                let shift = lateral * (0.32 * width).min(2f64.to_radians().tan() * self.leg_len);
                off[0] += shift;
                roll += 0.75 * shift / self.leg_len.max(1e-6);
            }
            let pace = 0.05 * clamp(self.speed / self.walk_speed.max(0.01), -1.0, 2.0);
            pitch += pace * self.move_dir[2];
            roll -= pace * self.move_dir[0];
            roll += -self.turn * 0.06;
        }
        off[1] += 0.012 * self.rig.body_h * self.osc(2.0, 0.0) * idle_w;
        off[1] += -crouch + jump;
        // Authored body tracks (custom actions and loop overlays).
        pitch += self.track("body_pitch").to_radians();
        roll += self.track("body_roll").to_radians();
        off[1] += self.track("body_lift") * self.leg_len.max(self.rig.body_h);
        let hb = euler(pitch, (0.25 * self.track("head_yaw")).to_radians(), roll);
        let pivot = self.rest[hub_bone];
        if !legs.is_empty() {
            let grounded = clamp(1.0 - jump / (0.1 * self.leg_len).max(1e-6), 0.0, 1.0);
            let w = self.run_weight();
            let pace = clamp(self.speed.abs() / self.walk_speed.max(1e-6), 0.0, 1.0);
            let walk = self.walk_settle * pace;
            let run = self.run_settle * clamp(self.speed.abs() / self.run_speed.max(1e-6), 0.0, 1.0);
            let gait = (1.0 - w) * walk + w * run;
            let floor = lerp(self.stand_settle, if self.humanoid { 0.0 } else { self.walk_settle }, pace);
            off[1] -= floor.max(gait) * grounded;
        }
        if let Some(c) = &curve {
            let (heading, point) = c[&hub_bone];
            self.set(hub_bone, X::new(hb.mul(&rot(UPV, heading)), add(add(pivot, off), hb.mv(sub(point, pivot)))));
        } else {
            self.set(hub_bone, X::new(hb, add(pivot, off)));
        }
        self.bob_vel = off[1] - self.prev_bob;
        self.prev_bob = off[1];
        // neck / head
        let ns = spine.len();
        let front = ns - 1 - hub;
        // A recipe clip that keys head_yaw directs the gaze itself: drop the
        // procedural look-around so authored holds and quick turns stay clean.
        let sweep = if self.recipe_authors("head_yaw") { 0.0 } else { idle_w * self.rig.style.head_sweep };
        let mut look_yaw = (22.0 * self.osc(1.0, 0.0) + 9.0 * self.osc(3.0, 1.0)).to_radians() * sweep;
        if let Some(lp) = self.look_point {
            let d = sub(inv.apply(lp), self.rest[spine[ns - 1]]);
            look_yaw = clamp(d[0].atan2(d[2]), -0.9, 0.9);
        }
        look_yaw += self.track("head_yaw").to_radians();
        let head_pitch = self.track("head_pitch").to_radians() + 0.04 * (TAU * self.gait_clock * 2.0).sin() * moving;
        let shake = 14f64.to_radians() * self.track("shake") * (self.time * 18.0).sin();
        let tilt = self.track("head_tilt").to_radians();
        let fm = front.max(1) as f64;
        // Spine arch (a hump, degrees in total) and lateral bend (a C curve), spread over the spine.
        let per = 1.0 / (ns.max(2) - 1) as f64;
        let (arch, bend) = (self.track("spine_arch").to_radians() * per, self.track("spine_bend").to_radians() * per);
        let shape = |front: bool| -> M3 { let sg = if front { 1.0 } else { -1.0 }; rot(UPV, sg * bend).mul(&rot(RIGHTV, sg * arch)) };
        let look_weights: Vec<f64> = (hub + 1..ns).map(|i| ((i - hub) as f64 / fm).powi(3)).collect();
        let look_total = { let t: f64 = look_weights.iter().sum(); if t == 0.0 { 1.0 } else { t } };
        // Spine twist: a turn about the spine's own axis, spread over the
        // trunk ahead of the hub; the head turns back so the gaze holds.
        let twist = self.track("spine_twist").to_radians();
        let trunk_n = (ns - 1).saturating_sub(hub + 1).max(1) as f64;
        let twist_at = |a: &Self, i: usize| -> M3 {
            if twist == 0.0 { return I3; }
            let axis = unit(sub(a.rest[spine[i]], a.rest[spine[i - 1]]));
            if i == ns - 1 && ns - 1 > hub + 1 { rot(axis, -twist) } else { rot(axis, twist / trunk_n) }
        };
        for i in hub + 1..ns {
            let share = 1.0 / fm;
            let lag = (i - hub) as f64 / fm;
            let look_share = look_weights[i - hub - 1] / look_total;
            let walk_yaw = if !legs.is_empty() { -0.03 * (TAU * self.gait_clock).sin() * moving * lag } else { 0.0 };
            let mut q = twist_at(self, i).mul(&shape(true)).mul(&euler(head_pitch * share, (look_yaw + shake) * look_share + walk_yaw, tilt * share));
            if let Some(c) = &curve { let x = self.carry_curve(spine[i], c, Some(q)); self.set(spine[i], x); continue; }
            if self.clip == "crawl" { q = rot(UPV, self.crawl_bend(i)).mul(&q); }
            let x = self.carry(spine[i], Some(q));
            self.set(spine[i], x);
        }
        for i in (0..hub).rev() {
            if let Some(c) = &curve { let x = self.carry_curve(spine[i], c, Some(shape(false))); self.set(spine[i], x); continue; }
            let q = rot(UPV, if self.clip == "crawl" { self.crawl_bend(i) } else { 0.0 }).mul(&shape(false));
            let x = self.carry(spine[i], Some(q));
            self.set(spine[i], x);
        }
        if curve.is_some() {
            let lift = self.ground_lift();
            if lift != 0.0 { for &b in &spine { self.g[b].o = add(self.g[b].o, scale(UPV, lift)); } }
        }
        // limbs
        for &si in &legs {
            let mut target = inv.apply(self.st[si].foot);
            if sole_lift > 0.0 { target = add(target, scale(UPV, sole_lift)); }
            self.solve(si, target, true, false);
        }
        let arms = self.arms.clone();
        for (ai, &si) in arms.iter().enumerate() {
            let mut t = self.arm_target(si, ai, moving, idle_w, &inv);
            if let Some((goal, w)) = self.authored_hand(si) { t = self.swing_toward(si, t, goal, w); }
            let clear = moving > 0.0 && self.action.is_empty();
            let t = self.clear_hand(si, t);
            self.solve(si, t, false, clear);
        }
        let apps = self.apps.clone();
        for (ai, &si) in apps.iter().enumerate() {
            let role = self.limb(si).role.clone();
            if role == "tail" {
                let bones = self.st[si].bones.clone();
                let lift = self.track("tail_lift").to_radians() / bones.len().max(1) as f64;
                for (k, &bone) in bones.iter().enumerate() {
                    let phase = TAU * self.tail_clock - k as f64 * 0.65;
                    let scale = self.rig.style.tail_wag;
                    let wag = phase.sin() * (0.11 + 0.09 * moving) * scale;
                    let x = self.carry(bone, Some(rot(RIGHTV, lift).mul(&euler(0.035 * phase.cos() * scale, wag, 0.0))));
                    self.set(bone, x);
                }
                continue;
            }
            if role == "wing" { self.pose_ground_wing(si, moving, idle_w); continue; }
            let l = self.st[si].length;
            let aif = ai as f64;
            let mut sway = scale([self.osc(1.0, aif), 0.5 * self.osc(2.0, aif * 2.0 + 1.5), self.osc(1.0, aif + 0.7)], 0.08 * l);
            sway = add(sway, [0.0, 0.06 * l * self.bob_vel * 30.0, -0.15 * l * moving]);
            sway = add(sway, scale([self.st[si].side * 0.3, 0.6, 0.2], l * self.track("arms_up")));
            let mut t = add(self.rest_end(si), sway);
            if let Some((goal, w)) = self.authored_hand(si) { t = self.swing_toward(si, t, goal, w); }
            self.solve(si, t, false, false);
        }
        for pi in 0..self.rig.parts.len() { self.pose_part(pi, moving, idle_w); }
        self.carry_unposed();
        if self.action == "takeoff" && self.action_t > 0.44 { self.release_to_flight(); }
    }

    fn release_to_flight(&mut self) {
        let launch = self.g.clone();
        let (clip, mt) = (self.clip.clone(), self.motion_time);
        self.clip = "fly".into();
        self.motion_time = self.action_t - actions()["takeoff"].length;
        self.pose();
        let flight = self.g.clone();
        self.clip = clip; self.motion_time = mt;
        let w = smooth(clamp((self.action_t - 0.44) / 0.56, 0.0, 1.0));
        for i in 0..self.parents.len() {
            let parent = self.parents[i];
            let (mut a, mut b) = (launch[i], flight[i]);
            if parent >= 0 { a = launch[parent as usize].inv().then(&a); b = flight[parent as usize].inv().then(&b); }
            let local = X::new(mix(&a.b, &b.b, w), lerp3(a.o, b.o, w));
            self.g[i] = if parent >= 0 { self.g[parent as usize].then(&local) } else { local };
        }
    }

    /// Wavelength and peak curvature of a legless body's lateral wave.
    pub fn slither_wave(&self) -> (f64, f64) {
        let spine = &self.rig.spine;
        let length = self.rig.body_len.max(0.05);
        let girth = self.rig.body_w.max(self.rig.body_h).max(0.01);
        let mut spans: Vec<f64> = spine.windows(2).map(|w| len(sub(self.rest[w[1]], self.rest[w[0]]))).collect();
        if spans.is_empty() { spans.push(length); }
        let amplitude = 0.1;
        let wavelength = (length / 1.5).max(4.0 * PI * PI * amplitude * 3.0 * girth).max(8.0 * length / spans.len() as f64);
        let maxspan = spans.iter().copied().fold(0.0, f64::max);
        let curvature = (4.0 * PI * PI * amplitude / wavelength).min(1.0 / (3.0 * girth)).min(0.3 / maxspan.max(1e-4));
        (wavelength, curvature)
    }

    fn slither_curve(&self) -> HashMap<usize, (f64, V3)> {
        let spine = &self.rig.spine;
        let length = self.rig.body_len.max(0.05);
        let (wavelength, curvature) = self.slither_wave();
        let pace = clamp(self.speed.abs() / self.walk_speed.max(0.01), 0.0, 1.0);
        let amplitude = curvature * (0.3 + 0.7 * pace);
        let k = TAU * length / wavelength;
        let phase = TAU * self.slither_phase;
        let coil = self.track("coil");
        let coil_angle = (0.80 * TAU).min(length / (3.0 * self.rig.body_w).max(0.05));
        let heading = |s: f64| -> f64 { let wave = -amplitude * length / k * (phase + k * s).cos(); (1.0 - coil) * wave + coil * coil_angle * (s - 0.5) };
        let progress: Vec<f64> = spine.iter().map(|b| self.spine_progress[b]).collect();
        let nodes: Vec<f64> = progress.iter().map(|&s| heading(s)).collect();
        let spans: Vec<f64> = progress.windows(2).map(|w| heading(0.5 * (w[0] + w[1]))).collect();
        let weights: Vec<f64> = progress.windows(2).map(|w| w[1] - w[0]).collect();
        let mut points = vec![self.rest[spine[0]]];
        for (i, h) in spans.iter().enumerate() {
            let p = add(*points.last().unwrap(), rot(UPV, *h).mv(sub(self.rest[spine[i + 1]], self.rest[spine[i]])));
            points.push(p);
        }
        let total = weights.iter().sum::<f64>().max(1e-6);
        let rest: Vec<V3> = spine.iter().map(|&b| self.rest[b]).collect();
        let mid = |pts: &[V3], jx: usize| scale(add(pts[jx], pts[jx + 1]), 0.5);
        let mut shift = ZERO;
        for (jx, w) in weights.iter().enumerate() { shift = add(shift, scale(sub(mid(&rest, jx), mid(&points, jx)), w / total)); }
        shift[1] = 0.0;
        spine.iter().zip(nodes).zip(points).map(|((&b, h), p)| (b, (h, add(p, shift)))).collect()
    }

    fn carry_curve(&self, i: usize, curve: &HashMap<usize, (f64, V3)>, q: Option<M3>) -> X {
        let p = self.parents[i] as usize;
        let gp = self.g[p];
        let (hp, pp) = curve[&p];
        let (h, pos) = curve[&i];
        let offset = rot(UPV, -hp).mv(sub(pos, pp));
        let r = rot(UPV, h - hp);
        X::new(gp.b.mul(&match q { Some(q) => r.mul(&q), None => r }), add(gp.o, gp.b.mv(offset)))
    }

    fn ground_lift(&self) -> f64 {
        let spine = &self.rig.spine;
        let depth = self.rig.body_h;
        let room = (spine.iter().map(|&b| self.rest[b][1]).fold(f64::INFINITY, f64::min) - depth).max(0.0);
        let posed = |bone: usize, point: V3| add(self.g[bone].b.mv(sub(point, self.rest[bone])), self.g[bone].o);
        let mut samples = vec![];
        for w in spine.windows(2) {
            let (a, b) = (w[0], w[1]);
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let point = sub(lerp3(self.rest[a], self.rest[b], t), scale(UPV, depth));
                let ww = smooth(t);
                samples.push((point, add(scale(posed(a, point), 1.0 - ww), scale(posed(b, point), ww))));
            }
        }
        let ns = spine.len();
        for (end, inner) in [(spine[0], spine[1.min(ns - 1)]), (spine[ns - 1], spine[ns.saturating_sub(2)])] {
            let point = sub(add(self.rest[end], scale(sub(self.rest[end], self.rest[inner]), 0.5)), scale(UPV, depth));
            samples.push((point, posed(end, point)));
        }
        let drop = samples.iter().map(|(p, m)| p[1] - m[1]).fold(0.0, f64::max);
        (drop - room).max(0.0)
    }

    fn crawl_bend(&self, i: usize) -> f64 {
        let n = self.rig.spine.len() - 1;
        let strain = 0.035 * (4.0 / n.max(1) as f64).min(1.0);
        strain * (TAU * self.gait_clock + 4.2 * i as f64 / n.max(1) as f64).sin()
    }

    fn pose_part(&mut self, pi: usize, moving: f64, idle_w: f64) {
        let p = self.rig.parts[pi].clone();
        let (b, f, fi) = (p.bone, p.frame, p.frame_inv);
        let mut rloc = I3;
        let ph = b as f64 * 0.37;
        match p.cap.as_str() {
            "look" => {
                let tl = self.otime.rem_euclid(IDLE_LOOP);
                let mut blink: f64 = 1.0;
                if idle_w > 0.5 { for bt in [1.6, 4.3] { let d = (tl - bt).abs(); if d < 0.09 { blink = blink.min(0.1 + 0.9 * d / 0.09); } } }
                rloc = rot(BACKV, (10.0 * self.osc(1.0, 0.3)).to_radians() * idle_w).mul(&M3::diag(1.0, 1.0, blink));
            }
            "flop" => {
                let a = 0.12 * self.osc(2.0, ph) * (0.5 + idle_w * 0.5) + clamp(self.bob_vel * 25.0, -0.4, 0.4) + 0.15 * moving * (TAU * self.gait_clock * 2.0).sin();
                rloc = rot(RIGHTV, a);
            }
            "flap" => {
                let a = 0.08 * self.osc(1.0, ph) * idle_w + 0.06 * (TAU * self.gait_clock).sin() * moving + self.track("flap") * 0.75 * (self.time * 9.0).sin();
                rloc = rot(BACKV, a);
                if let Some(stow) = Self::stow_rotation(&p, if moving > 0.5 { "move" } else { "stand" }) {
                    let spread = clamp(self.track("flap"), 0.0, 1.0);
                    let stow = mix(&I3, &stow, 1.0 - spread);
                    rloc = fi.mul(&stow).mul(&f).mul(&rloc);
                }
            }
            "sway" => { rloc = rot(RIGHTV, 0.18 * self.osc(2.0, ph)).mul(&rot(BACKV, 0.12 * self.osc(1.0, ph * 2.0))); }
            _ => {
                if p.part == "ear_pinna" && self.action == "scan" {
                    let side = if p.mirrored { -1.0 } else { 1.0 };
                    rloc = rot(UPV, side * self.track("head_yaw").to_radians());
                } else if p.part == "cervical_rib_hood" && self.action == "display" {
                    rloc = M3::diag(1.0 + 0.30 * self.track("spread"), 1.0, 1.0);
                }
            }
        }
        let x = self.carry(b, Some(f.mul(&rloc).mul(&fi)));
        self.set(b, x);
        for (k, jw) in p.jaws.iter().enumerate() {
            let open = self.hinge_open(&jw.role, moving, idle_w, ph + 0.6 * k as f64, false);
            let x = self.carry(jw.bone, Some(f.mul(&rot(jw.axis, jw.angle.to_radians() * open)).mul(&fi)));
            self.set(jw.bone, x);
        }
    }

    pub fn stow_rotation(p: &super::rig::PartInfo, state: &str) -> Option<M3> {
        let span = p.span?;
        if !p.stows.iter().any(|s| s == state) || len2(span) < 1e-12 { return None; }
        let span = unit(span);
        let back = unit([0.25 * span[0], 0.25 * span[1].max(0.0), -1.0]);
        Some(arc(span, back))
    }

    pub fn hinge_open(&self, role: &str, moving: f64, idle_w: f64, phase: f64, grasping: bool) -> f64 {
        let swimming = is_swim(&self.clip);
        match role {
            "jaw" => self.track("mouth") + 0.06 * (0.5 + 0.5 * self.osc(1.0, 2.0 + phase)) * idle_w,
            "digit" => if grasping { self.track("finger_curl") } else { 0.0 },
            "grip" => if grasping { self.track("grasp") } else { self.track("mouth").max(self.track("arms_up")) * 0.8 + 0.15 * (0.5 + 0.5 * self.osc(3.0, phase)) },
            "fin" => {
                let stroke = moving.max(if swimming { 1.0 } else { 0.0 });
                (0.15 + 0.35 * stroke) * (0.5 + 0.5 * (TAU * self.gait_clock * (1.0 + stroke) + phase).sin()) + 0.1 * idle_w * (0.5 + 0.5 * self.osc(2.0, phase))
            }
            "spine" => { let top = self.run_speed.max(1e-6); 0.7 * clamp(self.speed.abs() / top, 0.0, 1.0) * (1.0 - self.track("arms_up")) }
            "gill" => 0.5 + 0.5 * (TAU * self.otime / if swimming || moving > 0.5 { 1.4 } else { 2.6 } + phase).sin(),
            "lure" => 0.5 + 0.5 * self.osc(3.0, phase),
            "eye" => 0.3 * idle_w * self.osc(1.0, phase),
            _ => 0.0,
        }
    }
}
