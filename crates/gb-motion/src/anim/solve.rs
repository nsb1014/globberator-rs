//! Limb IK (rigid spans, hinges, hock and sprawl chains, curled arms), foot
//! roll, and the arm swing and trunk clearance that keep hands off the body.
use super::animator::*;
use super::m3::*;
use gb_core::math::*;
use std::f64::consts::{PI, TAU};

pub type Trunk = Vec<(V3, V3, f64, f64)>;

impl Animator {
    pub fn hip_now(&self, si: usize) -> V3 {
        let p = self.limb(si).parent_bone;
        self.g[p].apply(sub(self.st[si].rest_j[0], self.rest[p]))
    }

    pub fn rest_end(&self, si: usize) -> V3 {
        let p = self.limb(si).parent_bone;
        self.g[p].apply(sub(*self.st[si].rest_j.last().unwrap(), self.rest[p]))
    }

    /// The hand target for an arm this frame (the arm block of Animator.pose).
    pub fn arm_target(&mut self, si: usize, ai: usize, moving: f64, idle_w: f64, inv: &X) -> V3 {
        let spine = self.rig.spine.clone();
        let hub_bone = spine[self.rig.hub];
        let base = self.rest_end(si);
        let l = self.st[si].length;
        let side = self.st[si].side;
        let mut sweep = (TAU * (self.gait_clock + if side > 0.0 { 0.0 } else { 0.5 })).sin();
        if let Some(leg) = self.st[si].gait_leg {
            let phase = self.st[leg].phase;
            let progress = if phase < self.duty { phase / self.duty } else { 1.0 + (phase - self.duty) / (1.0 - self.duty) };
            let side_sign = if self.st[leg].side * side < 0.0 { -1.0 } else { 1.0 };
            sweep = -(PI * progress).cos() * side_sign * 1f64.copysign(self.speed);
        }
        let w = self.run_weight();
        let speed = (1.0 - w) * self.walk_speed + w * self.run_speed;
        let half_stride = speed * self.duty / self.gait_freq.max(1e-6) * 0.5;
        let swing = sweep * half_stride.atan2(self.leg_len) * moving.min(1.2);
        let clearance = if !self.legs.is_empty() { side * self.hand_clearance(si, 0.20 * l) * moving.min(1.0) } else { 0.0 };
        let shoulder = self.hip_now(si);
        let idle_turn = rot(RIGHTV, 0.03 * self.osc(2.0, ai as f64) * idle_w);
        let gp = self.g[self.limb(si).parent_bone];
        let outward = gp.b.mv(self.arm_info(si).out);
        let along_flank = sub(self.move_dir, scale(outward, dot(self.move_dir, outward)));
        let mut offset = sub(base, shoulder);
        let swing_axis = cross(unit(offset), along_flank);
        if len2(swing_axis) > 1e-10 {
            let mut a = swing * len(swing_axis);
            if let Some((lo, hi)) = self.limb(si).root_range { a = clamp(a, lo.to_radians(), hi.to_radians()); }
            offset = rot(swing_axis, a).mv(offset);
        }
        let mut t = add(add(shoulder, idle_turn.mv(offset)), [clearance, 0.0, 0.0]);
        if self.humanoid && w > 0.0 && self.st[si].run_hinge.is_some() {
            let forward = self.g[hub_bone].b.mv(self.move_dir);
            let running = self.running_arm(si, &gp, forward, outward, swing, sweep, clearance);
            let run_target = lerp3(t, add(shoulder, running), moving.min(1.0));
            t = if w < 1.0 { self.swing_toward(si, t, run_target, w) } else { run_target };
        }
        let up_w = self.track("arms_up");
        if up_w > 0.0 {
            let head = self.g[*spine.last().unwrap()].o;
            let hip = self.hip_now(si);
            let mut raised = add(hip, [side * 0.35 * l, 0.85 * l, 0.15 * l]);
            raised[1] = raised[1].max(head[1] + 0.1 * l);
            let goal = self.away_from_trunk(si, raised);
            t = self.swing_toward(si, t, goal, up_w);
        }
        let reach = self.track("reach");
        if reach > 0.0 && self.reach_target.is_some() {
            if self.reach_arm == Some(si) { let goal = inv.apply(self.reach_target.unwrap()); t = self.swing_toward(si, t, goal, reach); }
        } else if reach > 0.0 && (self.action != "grasp" || grasps(self.limb(si))) {
            let hip = self.hip_now(si);
            let reaching = add(hip, scale([side * 0.43, 0.08, 0.76], l));
            t = self.swing_toward(si, t, reaching, reach);
        }
        let feed = self.track("hand_to_mouth");
        if feed != 0.0 && ai == 0 {
            if let Some(m) = self.rig.parts.iter().find(|p| p.cap == "mouth" && !p.jaws.is_empty()).cloned() {
                let target = self.g[m.parent].apply(self.rest_rel(m.bone));
                t = self.swing_toward(si, t, target, feed);
            }
        }
        let wv = self.track("wave");
        if wv > 0.0 && ai == 0 {
            let hip = self.hip_now(si);
            let wave = (self.time * 9.0).sin();
            let raised_hand = if self.humanoid { [side * (0.69 + 0.10 * wave), 0.53, 0.20] } else { [side * (0.45 + 0.25 * wave), 0.75, 0.20] };
            let goal = self.away_from_trunk(si, add(hip, scale(raised_hand, l)));
            t = self.swing_toward(si, t, goal, wv);
        }
        t
    }

    fn running_arm(&self, si: usize, gp: &X, forward: V3, outward: V3, swing: f64, sweep: f64, clearance: f64) -> V3 {
        let st = &self.st[si];
        let (root, elbow, wrist) = (st.rest_j[0], st.rest_j[1], st.rest_j[2]);
        let mut upper = gp.b.mv(sub(elbow, root));
        let mut lower = gp.b.mv(sub(wrist, elbow));
        let hinge = gp.b.mv(st.run_hinge.unwrap());
        let l = self.limb(si);
        let (low, high) = l.joint_limits.first().copied().flatten().map(|(a, b)| (a.to_radians(), b.to_radians())).unwrap_or((0.0, PI));
        let excursion = 16f64.to_radians().min(0.4 * (high - low));
        let middle = clamp(72f64.to_radians(), low + excursion, high - excursion);
        let flex = middle + sweep * excursion;
        lower = rot(hinge, flex - angle(upper, lower)).mv(lower);
        let tangent = sub(forward, scale(outward, dot(forward, outward)));
        if len2(tangent) > 1e-8 {
            let direction = unit(tangent);
            let neutral = reject(upper, direction);
            if len2(neutral) > 1e-8 {
                let axis = unit(cross(neutral, direction));
                let rest_angle = dot(upper, direction).atan2(len(neutral));
                let mut turn = 1.9 * swing * len(tangent) - rest_angle;
                if let Some((lo, hi)) = l.root_range { turn = clamp(turn, lo.to_radians(), hi.to_radians()); }
                let r = rot(axis, turn);
                upper = r.mv(upper); lower = r.mv(lower);
            }
        }
        let mut chord = add(upper, lower);
        chord = scale(unit(add(chord, scale(RIGHTV, clearance))), len(chord));
        let side = st.side;
        if let Some(leg) = st.gait_leg {
            if side * self.st[leg].side > 0.0 {
                let lr = &self.limb(leg).radii;
                let edge = self.st[leg].bones.iter().take(2).zip(lr).map(|(&b, r)| side * self.g[b].o[0] + r).fold(f64::NEG_INFINITY, f64::max);
                let width = l.hand_width.unwrap_or(0.05 * st.length);
                let lateral = (0.9 * len(chord)).min(edge + width - side * self.hip_now(si)[0]);
                if lateral > side * chord[0] {
                    let sagittal = unit([0.0, chord[1], chord[2]]);
                    chord = add(scale(RIGHTV, side * lateral), scale(sagittal, (len2(chord) - lateral * lateral).max(0.0).sqrt()));
                }
            }
        }
        chord
    }

    fn hand_clearance(&self, si: usize, limit: f64) -> f64 {
        let side = self.st[si].side;
        let knees: Vec<usize> = self.legs.iter().copied().filter(|&l| self.st[l].side * side > 0.0).collect();
        if side == 0.0 || knees.is_empty() { return 0.0; }
        let edge = knees.iter().flat_map(|&leg| self.st[leg].rest_j.iter().take(2).zip(self.limb(leg).radii.iter()).map(|(jt, r)| jt[0].abs() + r).collect::<Vec<_>>()).fold(f64::NEG_INFINITY, f64::max);
        let width = self.limb(si).hand_width.unwrap_or(0.05 * self.st[si].length);
        let hand = self.st[si].rest_j.last().unwrap()[0].abs();
        clamp(edge + width - hand, 0.0, limit)
    }

    // ------------------------------------------------------------ arm clearance
    pub fn trunk(&self, posed: bool) -> Trunk {
        let radii = if self.rig.spine_radii.is_empty() { vec![(self.rig.body_w, self.rig.body_h); self.rig.spine.len()] } else { self.rig.spine_radii.clone() };
        self.rig.spine.iter().zip(radii).map(|(&b, (w, h))| {
            if posed { (self.g[b].o, unit(self.g[b].b.mv(RIGHTV)), w, h) } else { (self.rest[b], RIGHTV, w, h) }
        }).collect()
    }

    pub fn trunk_gap(trunk: &Trunk, p: V3) -> (f64, Option<V3>) {
        let mut best = (f64::INFINITY, None);
        let pairs: Vec<((V3, V3, f64, f64), (V3, V3, f64, f64))> = if trunk.len() > 1 { trunk.windows(2).map(|w| (w[0], w[1])).collect() } else { vec![(trunk[0], trunk[0])] };
        for ((a, ea, wa, ha), (b, eb, wb, hb)) in pairs {
            let d = sub(b, a);
            let span = len2(d);
            let s = if span > 1e-12 { clamp(dot(sub(p, a), d) / span, 0.0, 1.0) } else { 0.0 };
            let tangent = if span > 1e-12 { unit(d) } else { UPV };
            let r = sub(p, add(a, scale(d, s)));
            let mut across = lerp3(ea, eb, s);
            across = reject(across, tangent);
            if len2(across) < 1e-12 { continue; }
            across = unit(across);
            let (w, h) = (wa + (wb - wa) * s, ha + (hb - ha) * s);
            let dist = len(r);
            let (gap, out) = if dist < 1e-9 { (-w.min(h), None) } else {
                let out = scale(r, 1.0 / dist);
                let (x, y) = (dot(out, across), dot(out, cross(tangent, across)));
                let q = hypot2(x, y);
                let radius = if q < 1e-6 { w.min(h) } else { 1.0 / hypot2(x / q / w, y / q / h) };
                (dist - radius, Some(out))
            };
            if gap < best.0 { best = (gap, out); }
        }
        best
    }

    pub fn arm_info(&mut self, si: usize) -> ArmInfo {
        if let Some(c) = &self.st[si].clear { return c.clone(); }
        let st = self.st[si].clone();
        let l = self.limb(si).clone();
        let (len_, rj) = (st.length, &st.rest_j);
        let hand = l.radii.last().copied().unwrap_or(0.05 * len_);
        let trunk = self.trunk(false);
        let (rest_gap, _) = Self::trunk_gap(&trunk, *rj.last().unwrap());
        let radii = if l.radii.is_empty() { vec![0.05 * len_; rj.len()] } else { l.radii.clone() };
        let mut clearance = vec![];
        for k in 0..rj.len() - 1 {
            for fraction in [0.5, 1.0] {
                let p = lerp3(rj[k], rj[k + 1], fraction);
                let radius = (1.0 - fraction) * radii.get(k).copied().unwrap_or(0.0) + fraction * radii.get(k + 1).copied().unwrap_or(0.0);
                let (gap, _) = Self::trunk_gap(&trunk, p);
                clearance.push((k, fraction, radius.min(gap)));
            }
        }
        let (_, out) = Self::trunk_gap(&trunk, rj[0]);
        let out = out.unwrap_or(if st.side != 0.0 { [st.side, 0.0, 0.0] } else { UPV });
        let stand = rj.last().unwrap()[1] - if self.humanoid { 0.0 } else { self.walk_settle };
        let info = ArmInfo {
            hand: (hand + 0.15 * len_).min(rest_gap).max(0.0),
            span_clearance: clearance,
            floor: stand.min(0.5 * len_).max(0.0).max(l.hand_reach / 0.75),
            curl: Self::curl_table(rj),
            out,
        };
        self.st[si].clear = Some(info.clone());
        info
    }

    fn clear_arm_spans(&mut self, si: usize, joints: Vec<V3>) -> Vec<V3> {
        let trunk = self.trunk(true);
        let root = joints[0];
        let info = self.arm_info(si);
        let mut joints = joints;
        let length = self.st[si].length;
        let pb = self.limb(si).parent_bone;
        for _ in 0..4 {
            let mut worst = 0.0001 * length;
            let mut correction = None;
            for &(k, fraction, required) in &info.span_clearance {
                let point = lerp3(joints[k], joints[k + 1], fraction);
                let (gap, out) = Self::trunk_gap(&trunk, point);
                if required - gap <= worst { continue; }
                let out = out.unwrap_or_else(|| self.g[pb].b.mv(info.out));
                let axis = cross(sub(point, root), out);
                if len(axis) > 0.001 * length {
                    worst = required - gap;
                    correction = Some(rot(axis, (worst / len(axis)).min(15f64.to_radians())));
                }
            }
            let Some(c) = correction else { break };
            joints = joints.iter().map(|p| add(root, c.mv(sub(*p, root)))).collect();
        }
        joints
    }

    pub fn swing_toward(&self, si: usize, target: V3, goal: V3, weight: f64) -> V3 {
        let root = self.hip_now(si);
        let (a, b) = (sub(target, root), sub(goal, root));
        if len2(a) < 1e-12 || len2(b) < 1e-12 { return lerp3(target, goal, weight); }
        let turn = quat_slerp(QID, rotation_difference(a, b), weight);
        add(root, scale(quat_rotate(turn, unit(a)), len(a) + (len(b) - len(a)) * weight))
    }

    pub fn away_from_trunk(&mut self, si: usize, target: V3) -> V3 {
        let root = self.hip_now(si);
        let offset = sub(target, root);
        let info_out = self.arm_info(si).out;
        let out = unit(self.g[self.limb(si).parent_bone].b.mv(info_out));
        if len2(offset) < 1e-12 { return target; }
        let least = 20f64.to_radians().sin();
        let along = dot(unit(offset), out);
        if along >= least { return target; }
        let mut tangent = sub(offset, scale(out, dot(offset, out)));
        if len2(tangent) < 1e-12 { tangent = sub(UPV, scale(out, dot(UPV, out))); }
        let direction = add(scale(out, least), scale(unit(tangent), (1.0 - least * least).sqrt()));
        add(root, scale(direction, len(offset)))
    }

    pub fn clear_hand(&mut self, si: usize, t: V3) -> V3 {
        let info = self.arm_info(si);
        let trunk = self.trunk(true);
        let mut t = t;
        for _ in 0..3 {
            let (gap, out) = Self::trunk_gap(&trunk, t);
            if gap >= info.hand - 1e-6 { break; }
            let out = out.unwrap_or_else(|| unit(self.g[self.limb(si).parent_bone].b.mv(info.out)));
            t = add(t, scale(out, info.hand - gap));
        }
        let mut world = self.world.apply(t);
        let stand = info.floor;
        let drop = self.ground_at(world)[1] + stand - world[1];
        if drop > 0.0 && stand > 1e-6 {
            let band = 0.25 * stand;
            world[1] += drop - band * (1.0 - (-drop / band).exp());
            t = self.world.inv().apply(world);
        }
        t
    }

    // ------------------------------------------------------------ arm chains
    pub fn curl_table(rj: &[V3]) -> Option<CurlTable> {
        if rj.len() < 3 { return None; }
        let v: Vec<V3> = rj.windows(2).map(|w| sub(w[1], w[0])).collect();
        let mut bends = vec![];
        let mut frames = vec![I3];
        for k in 1..v.len() {
            let (a, b) = (unit(v[k - 1]), unit(v[k]));
            let axis = cross(a, b);
            let ang = len(axis).atan2(dot(a, b));
            let axis = if len(axis) > 1e-9 { unit(axis) } else { RIGHTV };
            bends.push((axis, ang));
            let f = rot(axis, ang).mul(frames.last().unwrap());
            frames.push(f);
        }
        let top = bends.iter().map(|b| b.1).fold(0.0, f64::max);
        if top < 2f64.to_radians() { return None; }
        let mut table = CurlTable { v, bends, frames, samples: vec![], rest: len(sub(*rj.last().unwrap(), rj[0])) };
        let high = if table.v.len() == 2 { 165f64.to_radians() / top } else { 3f64.min(165f64.to_radians() / top) };
        for i in 0..65 {
            let s = high * i as f64 / 64.0;
            let d = len(*Self::curl_points(&table, s).last().unwrap());
            if let Some(last) = table.samples.last() { if d >= last.1 { break; } }
            table.samples.push((s, d));
        }
        if table.samples.len() > 1 { Some(table) } else { None }
    }

    pub fn curl_points(table: &CurlTable, s: f64) -> Vec<V3> {
        let (v, bends, f) = (&table.v, &table.bends, &table.frames);
        let mut points = vec![ZERO, v[0]];
        let mut curled = I3;
        for k in 1..v.len() {
            let (axis, ang) = bends[k - 1];
            curled = curled.mul(&f[k - 1].inv()).mul(&rot(axis, s * ang)).mul(&f[k - 1]);
            let p = add(*points.last().unwrap(), curled.mv(f[k].inv().mv(v[k])));
            points.push(p);
        }
        points
    }

    fn curl_chain(&self, table: &CurlTable, gp: &X, root: V3, target: V3) -> Vec<V3> {
        let samples = &table.samples;
        let mut d = len(sub(target, root));
        let full = samples[0].1;
        let band = 0.5 * (full - table.rest);
        if band > 1e-6 && d > full - band { d = full - band * (-(d - full + band) / band).exp(); }
        let s = if d >= samples[0].1 { samples[0].0 } else if d <= samples.last().unwrap().1 { samples.last().unwrap().0 } else {
            let i = (1..samples.len()).find(|&i| samples[i].1 <= d).unwrap();
            let ((mut s0, mut d0), (mut s1, mut d1)) = (samples[i - 1], samples[i]);
            let mut s = s0;
            for _ in 0..3 {
                s = s0 + (s1 - s0) * (d0 - d) / (d0 - d1).max(1e-12);
                let ds = len(*Self::curl_points(table, s).last().unwrap());
                if (ds - d).abs() < 1e-6 { break; }
                if ds > d { s0 = s; d0 = ds; } else { s1 = s; d1 = ds; }
            }
            s
        };
        let points: Vec<V3> = Self::curl_points(table, s).iter().map(|p| gp.b.mv(*p)).collect();
        let chord = *points.last().unwrap();
        let aim = sub(target, root);
        let turn = if len2(aim) > 1e-12 && len2(chord) > 1e-12 { arc(unit(chord), unit(aim)) } else { I3 };
        points.iter().map(|p| add(root, turn.mv(*p))).collect()
    }

    /// Solve rigid spans, individual hinges or multi-bend chains toward `target`.
    /// Turn a limb's girdle about its top by its share of the limb's swing:
    /// the fore-and-aft turn that takes the rest line from the root joint to
    /// the limb's end onto the line to `target`. The limb is then solved from
    /// the moved joint.
    pub fn follow_girdle(&mut self, si: usize, target: V3) {
        let Some((gb, follow)) = self.limb(si).girdle else { return };
        let carried = self.carry(gb, None);
        let rj = &self.st[si].rest_j;
        let root = carried.apply(sub(rj[0], self.rest[gb]));
        let rest_line = sub(carried.apply(sub(*rj.last().unwrap(), self.rest[gb])), root);
        let line = sub(target, root);
        // A girdle swings fore and aft: only the turn about the body's own
        // side axis, so a foot placed toward the midline does not turn it in.
        let side = unit(carried.b.mv([1.0, 0.0, 0.0]));
        let flat = |v: V3| sub(v, scale(side, dot(v, side)));
        let (a, b) = (flat(rest_line), flat(line));
        let turn = if len2(a) > 1e-14 && len2(b) > 1e-14 { rot(side, follow * dot(cross(a, b), side).atan2(dot(a, b))) } else { I3 };
        self.set(gb, X::new(turn.mul(&carried.b), carried.o));
    }

    pub fn solve(&mut self, si: usize, target: V3, is_leg: bool, clear_flank: bool) {
        self.follow_girdle(si, target);
        let pb = self.limb(si).parent_bone;
        let gp = self.g[pb];
        let rj = self.st[si].rest_j.clone();
        let lens = self.st[si].lengths.clone();
        let n = rj.len();
        let mut j: Vec<V3> = rj.iter().map(|p| gp.apply(sub(*p, self.rest[pb]))).collect();
        let root = j[0];
        let mut target = target;
        let mut end_b = I3;
        if is_leg && self.st[si].knuckle_level.is_some() {
            end_b = self.st[si].knuckle_level.unwrap();
            target = sub(target, end_b.mv(self.st[si].knuckle_local.unwrap()));
        } else if is_leg {
            let (ang, pivot) = self.foot_roll(si, None, None);
            self.st[si].pivot = Some(pivot);
            end_b = self.foot_basis(si, ang);
            target = add(sub(target, self.st[si].sole_local), sub(pivot, end_b.mv(pivot)));
        }
        let side = self.st[si].side;
        let length = self.st[si].length;
        let curl = if !is_leg { self.arm_info(si).curl } else { None };
        if lens.len() == 1 {
            let d = sub(target, root);
            j[1] = add(root, scale(unit(if len2(d) > 1e-10 { d } else { sub(j[1], root) }), lens[0]));
        } else if let Some(table) = curl.as_ref() {
            j = self.curl_chain(table, &gp, root, target);
        } else if lens.len() == 2 {
            let d = sub(target, root);
            let distance = clamp(len(d), (lens[0] - lens[1]).abs() + 1e-5, lens[0] + lens[1] - 1e-5);
            let axis = if len2(d) > 1e-10 { unit(d) } else { unit(sub(j[n - 1], root)) };
            let rest_axis = unit(sub(rj[2], rj[0]));
            let mut rest_bend = reject(sub(rj[1], rj[0]), rest_axis);
            if is_leg && self.st[si].knuckle_level.is_none() && !sprawls(&rj, side, length, SPRAWL_LIMIT) {
                rest_bend = [0.0, 0.0, if rest_bend[2] >= 0.0 { 1.0 } else { -1.0 }];
            } else if !is_leg {
                if let Some(Some(br)) = self.st[si].bend_ref.first() { rest_bend = cross(rest_axis, *br); }
            }
            let bend_hint = gp.b.mv(rest_bend);
            let mut knee = two_span(root, axis, distance, (lens[0], lens[1]), bend_hint);
            if is_leg && self.st[si].knuckle_level.is_none() {
                let along = dot(sub(knee, root), axis);
                let pole = sub(sub(knee, root), scale(axis, along));
                if len2(pole) > 1e-12 {
                    let lean = Self::lean(&gp, &rj, axis);
                    knee = self.leg_joint(si, &gp, root, root, axis, along, len(pole), unit(pole), sub(rj[1], rj[0]), &lean);
                }
            }
            j = vec![root, knee, add(root, scale(axis, distance))];
        } else if is_leg && n > 3 && sprawls(&rj, side, length, SPRAWL_LIMIT) {
            j = self.sprawl_chain(si, &gp, root, target);
        } else if is_leg && n == 4 {
            j = self.hock_chain(si, &gp, root, target);
        } else if len(sub(target, root)) >= lens.iter().sum::<f64>() * 0.999 {
            let d = unit(sub(target, root));
            for k in 1..n { j[k] = add(j[k - 1], scale(d, lens[k - 1])); }
        } else {
            for _ in 0..12 {
                j[n - 1] = target;
                for k in (0..n - 1).rev() { j[k] = add(j[k + 1], scale(unit(sub(j[k], j[k + 1])), lens[k])); }
                j[0] = root;
                for k in 1..n { j[k] = add(j[k - 1], scale(unit(sub(j[k], j[k - 1])), lens[k - 1])); }
                if len(sub(j[n - 1], target)) < 0.001 { break; }
            }
            self.settle_joints(si, &gp, root, &mut j, is_leg);
        }
        let aim = j[n - 1];
        let mut held = vec![];
        let nl = self.limb(si).joint_limits.len();
        for k in 1..(n - 1).min(nl + 1) {
            if let Some(c) = self.limit_bend(si, k, sub(j[k], j[k - 1]), sub(j[k + 1], j[k]), &gp) {
                held.push(k);
                for i in k + 1..n { j[i] = add(j[k], c.mv(sub(j[i], j[k]))); }
            }
        }
        if !held.is_empty() {
            j = self.restore_length(si, j, &gp, len(sub(aim, root)), &held);
            if len2(sub(j[n - 1], root)) > 1e-12 && len2(sub(aim, root)) > 1e-12 {
                let swing = arc(unit(sub(j[n - 1], root)), unit(sub(aim, root)));
                j = j.iter().map(|p| add(root, swing.mv(sub(*p, root)))).collect();
            }
        }
        if clear_flank { j = self.clear_arm_spans(si, j); }
        // Authored swivel: turn the inner joints about the root-to-end line
        // (positive lifts the elbow or knee outward, mirrored per side).
        if let Some(sw) = self.limb_track(si, "swivel") {
            let axis = sub(j[n - 1], root);
            if sw != 0.0 && len2(axis) > 1e-12 && n > 2 {
                let sign = if side < 0.0 { 1.0 } else { -1.0 };
                let r = rot(unit(axis), sign * sw.to_radians());
                for k in 1..n - 1 { j[k] = add(root, r.mv(sub(j[k], root))); }
            }
        }
        let bones = self.st[si].bones.clone();
        let mut prev = gp.b;
        for k in 0..n - 1 {
            let d0 = unit(gp.b.mv(sub(rj[k + 1], rj[k])));
            let d1 = unit(sub(j[k + 1], j[k]));
            let b = arc(d0, d1).mul(&gp.b);
            self.set(bones[k], X::new(b, j[k]));
            prev = b;
        }
        if !is_leg {
            end_b = prev;
            // Authored wrist: pitch (tip up), yaw (tip outward), roll (outward), in degrees.
            let (wp, wy, wr) = (self.limb_track(si, "hand_pitch"), self.limb_track(si, "hand_yaw"), self.limb_track(si, "hand_roll"));
            if wp.is_some() || wy.is_some() || wr.is_some() {
                let m = if side < 0.0 { -1.0 } else { 1.0 };
                end_b = end_b.mul(&euler(-wp.unwrap_or(0.0).to_radians(), m * wy.unwrap_or(0.0).to_radians(), -m * wr.unwrap_or(0.0).to_radians()));
            }
        }
        else if self.st[si].knuckle_level.is_some() && self.st[si].swinging {
            let follow = (PI * clamp(self.st[si].swing_t, 0.0, 1.0)).sin();
            end_b = mix(&end_b, &prev, follow);
        }
        self.set(bones[n - 1], X::new(end_b, j[n - 1]));
        self.pose_joint_support(si);
    }

    pub fn foot_basis(&self, si: usize, pitch: f64) -> M3 {
        let mut basis = rot(RIGHTV, pitch);
        if self.limb(si).socket { let f = self.st[si].tip_frame; basis = f.mul(&basis).mul(&f.inv()); }
        basis
    }

    pub fn foot_roll(&self, si: usize, stance_phase: Option<f64>, profile: Option<&str>) -> (f64, V3) {
        let (pitch, mut pivot) = self.roll_profile(si, stance_phase, profile);
        if let Some(surface) = &self.st[si].pad_roll_surface {
            if pitch.abs() > 1e-5 {
                let local_up = self.foot_basis(si, pitch).t().mv(UPV);
                let response = sub(UPV, local_up);
                if len2(response) > 1e-12 {
                    let rise = self.st[si].sole_local[1] - surface.iter().map(|p| dot(*p, local_up)).fold(f64::INFINITY, f64::min);
                    pivot = add(pivot, scale(response, (rise - dot(pivot, response)) / len2(response)));
                }
            }
        }
        (pitch, pivot)
    }

    fn roll_profile(&self, si: usize, stance_phase: Option<f64>, profile: Option<&str>) -> (f64, V3) {
        let st = &self.st[si];
        let contacts = st.contacts.as_ref();
        let stance = self.limb(si).stance.as_deref();
        let moving = stance_phase.is_some() || self.moving();
        let strike = if stance == Some("plantigrade") { 12f64.to_radians() } else { 0.0 };
        let toe_off_deg = match stance { Some("plantigrade") => 30.0, Some("digitigrade") => 22.0, Some("unguligrade") => 15.0, _ => 0.0 };
        let mut roll_weight = if profile == Some("walk") { 0.6 } else { 1.0 };
        if stance_phase.is_none() && matches!(self.profile.as_str(), "walk" | "run") { roll_weight = 0.6 + 0.4 * self.run_weight(); }
        let toe_off = (toe_off_deg as f64).to_radians() * roll_weight;
        let clearance = if self.humanoid { 0.20 } else { 0.35 };
        if stance_phase.is_none() && st.swinging {
            let s = clamp(st.swing_t, 0.0, 1.0);
            let mut ang = -clearance * (PI * s).sin();
            if let (Some(c), true) = (contacts, moving) {
                let fade = 1.0 - smooth(clamp(s / 0.35, 0.0, 1.0));
                let landing = if strike != 0.0 { smooth(clamp((s - 0.6) / 0.4, 0.0, 1.0)) } else { 0.0 };
                ang += toe_off * fade - strike * landing;
                let toe = add(sub(c.toe, c.sole), st.sole_local);
                let heel = add(sub(c.heel, c.sole), st.sole_local);
                return (ang, add(scale(toe, fade), scale(heel, landing)));
            }
            return (ang, ZERO);
        }
        let Some(c) = contacts else { return (0.0, ZERO) };
        if !moving { return (0.0, ZERO); }
        let t = stance_phase.unwrap_or_else(|| clamp(st.stance_t, 0.0, 1.0));
        if t < 0.15 && strike != 0.0 { return (-strike * (1.0 - smooth(t / 0.15)), add(sub(c.heel, c.sole), st.sole_local)); }
        if t > 0.6 && toe_off != 0.0 { return (toe_off * smooth((t - 0.6) / 0.4), add(sub(c.toe, c.sole), st.sole_local)); }
        (0.0, ZERO)
    }

    fn hock_chain(&self, si: usize, gp: &X, root: V3, target: V3) -> Vec<V3> {
        let st = &self.st[si];
        let (rj, lens) = (&st.rest_j, &st.lengths);
        let (a, b, c) = (lens[0], lens[1], lens[2]);
        let mut target = target;
        let mut line = sub(target, root);
        let lean = Self::lean(gp, rj, line);
        let rest_lower = unit(lean.mv(gp.b.mv(sub(rj[3], rj[2]))));
        let straight = if len2(line) > 1e-12 { unit(line) } else { rest_lower };
        if st.swinging && len(sub(sub(target, scale(rest_lower, c)), root)) > a + b - 1e-4 {
            let (mut near, mut far) = (0.0, len(line));
            for _ in 0..30 {
                let mid = (near + far) * 0.5;
                if len(sub(add(root, scale(straight, mid)), add(scale(rest_lower, c), root))) > a + b - 1e-4 { far = mid; } else { near = mid; }
            }
            target = add(root, scale(straight, near));
            line = sub(target, root);
        }
        let _ = line;
        let mut hock = sub(target, scale(rest_lower, c));
        let mut blend = 0.0;
        for _ in 0..24 {
            let reach = len(sub(hock, root));
            if (a - b).abs() + 1e-4 <= reach && reach <= a + b - 1e-4 { break; }
            blend += 1.0 / 24.0;
            let toward = if reach > a + b - 1e-4 { straight } else { neg(straight) };
            hock = sub(target, scale(unit(lerp3(rest_lower, toward, blend)), c));
        }
        let upper = sub(hock, root);
        let distance = clamp(len(upper), (a - b).abs() + 1e-5, a + b - 1e-5);
        let axis = if len2(upper) > 1e-12 { unit(upper) } else { unit(gp.b.mv(sub(rj[2], rj[0]))) };
        let rest_axis = unit(sub(rj[2], rj[0]));
        let rest_bend = reject(sub(rj[1], rj[0]), rest_axis);
        let hint = lean.mv(gp.b.mv([0.0, 0.0, if rest_bend[2] >= 0.0 { 1.0 } else { -1.0 }]));
        let mut knee = two_span(root, axis, distance, (a, b), hint);
        let along = dot(sub(knee, root), axis);
        let pole = sub(sub(knee, root), scale(axis, along));
        if len2(pole) > 1e-12 { knee = self.leg_joint(si, gp, root, root, axis, along, len(pole), unit(pole), sub(rj[1], rj[0]), &lean); }
        vec![root, knee, add(root, scale(axis, distance)), target]
    }

    fn sprawl_chain(&self, si: usize, gp: &X, root: V3, target: V3) -> Vec<V3> {
        let rj = &self.st[si].rest_j;
        let n = rj.len();
        let up = gp.b.mv(UPV);
        let heading = reject(gp.b.mv(sub(rj[n - 1], rj[0])), up);
        let wanted = reject(sub(target, root), up);
        let mut turn = I3;
        if len2(heading) > 1e-12 && len2(wanted) > 1e-12 {
            let (a, b) = (unit(heading), unit(wanted));
            turn = rot(up, dot(cross(a, b), up).atan2(dot(a, b)));
        }
        let r: Vec<V3> = rj.iter().map(|p| turn.mv(gp.b.mv(sub(*p, rj[0])))).collect();
        let line = r[n - 1];
        let bend = (1..n - 1).max_by(|&x, &y| {
            let f = |i: usize| len(sub(r[i], scale(line, dot(r[i], line) / len2(line).max(1e-12))));
            f(x).partial_cmp(&f(y)).unwrap()
        }).unwrap();
        let base = add(root, r[bend - 1]);
        let (a, b) = (len(sub(r[bend], r[bend - 1])), len(sub(r[n - 1], r[bend])));
        let reach = sub(target, base);
        let distance = clamp(len(reach), (a - b).abs() + 1e-5, a + b - 1e-5);
        let axis = if len2(reach) > 1e-12 { unit(reach) } else { unit(sub(r[n - 1], r[bend - 1])) };
        let rest_chord = unit(sub(r[n - 1], r[bend - 1]));
        let hint = reject(sub(r[bend], r[bend - 1]), rest_chord);
        let knee = two_span(base, axis, distance, (a, b), hint);
        let mut j: Vec<V3> = (0..bend).map(|i| add(root, r[i])).collect();
        j.push(knee);
        let carry = arc(unit(sub(r[n - 1], r[bend])), unit(sub(add(base, scale(axis, distance)), knee)));
        for i in bend + 1..n { j.push(add(knee, carry.mv(sub(r[i], r[bend])))); }
        j
    }

    fn settle_joints(&self, si: usize, gp: &X, root: V3, j: &mut [V3], is_leg: bool) {
        let rj = &self.st[si].rest_j;
        let n = j.len();
        let lean = if is_leg { Self::lean(gp, rj, sub(j[n - 1], root)) } else { I3 };
        let reps = if is_leg { 4 } else { 1 };
        for _ in 0..reps {
            for k in 1..n - 1 {
                let rest_axis = unit(sub(rj[k + 1], rj[k - 1]));
                let rest_bend = sub(rj[k], rj[k - 1]);
                let authored = gp.b.mv(reject(rest_bend, rest_axis));
                let chord = unit(sub(j[k + 1], j[k - 1]));
                let offset = sub(j[k], j[k - 1]);
                let radial = sub(offset, scale(chord, dot(offset, chord)));
                let pole = sub(authored, scale(chord, dot(authored, chord)));
                if len2(chord) <= 1e-10 || len2(pole) <= 1e-12 { continue; }
                if is_leg { j[k] = self.leg_joint(si, gp, root, j[k - 1], chord, dot(offset, chord), len(radial), unit(pole), sub(rj[k], rj[0]), &lean); }
            }
        }
    }

    pub fn lean(gp: &X, rj: &[V3], line: V3) -> M3 {
        let rest_line = gp.b.mv(sub(rj[rj.len() - 1], rj[0]));
        if len2(rest_line) < 1e-12 || len2(line) < 1e-12 { return I3; }
        arc(unit(rest_line), unit(line))
    }

    #[allow(clippy::too_many_arguments)]
    fn leg_joint(&self, si: usize, gp: &X, root: V3, previous: V3, chord: V3, along: f64, radius: f64, pole: V3, rest_offset: V3, lean: &M3) -> V3 {
        let center = add(previous, scale(chord, along));
        let st = &self.st[si];
        let side = if st.side == 0.0 { 1.0 } else { st.side };
        if sprawls(&st.rest_j, side, st.length, SPRAWL_LIMIT) { return add(center, scale(pole, radius)); }
        let across = gp.b.mv(RIGHTV);
        let other = cross(chord, pole);
        let (a, b) = (dot(pole, across), dot(other, across));
        let reach = hypot2(a, b) * radius;
        let want = dot(lean.mv(gp.b.mv(rest_offset)), across) - dot(sub(center, root), across);
        if reach < 1e-9 { return add(center, scale(pole, radius)); }
        let (base, spread) = (b.atan2(a), clamp(want / reach, -1.0, 1.0).acos());
        let wrap = |t: f64| t.sin().atan2(t.cos()).abs();
        let ang = if wrap(base + spread) <= wrap(base - spread) { base + spread } else { base - spread };
        add(center, scale(add(scale(pole, ang.cos()), scale(other, ang.sin())), radius))
    }
}
