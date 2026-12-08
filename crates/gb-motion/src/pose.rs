//! Posing over an assembled creature. Bones carry no rest rotation, so a
//! bone's world rotation is the product of local rotations from the root.
//! World queries are always computed fresh (as three.js getWorld* does).
use gb_core::math::*;
use gb_rig::Asset;

#[derive(Clone)]
pub struct Poser {
    pub parent: Vec<Option<usize>>,
    pub rest: Vec<V3>,
    pub rest_local: Vec<V3>,
    pub q: Vec<Quat>,
    pub t: Vec<V3>,
}

/// Intrinsic XYZ Euler (three.js 'XYZ'), radians.
pub fn euler_xyz(x: f64, y: f64, z: f64) -> Quat {
    let (c1, c2, c3) = ((x / 2.0).cos(), (y / 2.0).cos(), (z / 2.0).cos());
    let (s1, s2, s3) = ((x / 2.0).sin(), (y / 2.0).sin(), (z / 2.0).sin());
    [s1 * c2 * c3 + c1 * s2 * s3, c1 * s2 * c3 - s1 * c2 * s3, c1 * c2 * s3 + s1 * s2 * c3, c1 * c2 * c3 - s1 * s2 * s3]
}

impl Poser {
    pub fn new(asset: &Asset) -> Self {
        let parent: Vec<Option<usize>> = asset.bones.iter().map(|b| b.parent).collect();
        let rest: Vec<V3> = asset.bones.iter().map(|b| b.rest).collect();
        let rest_local = (0..rest.len()).map(|i| match parent[i] { Some(p) => sub(rest[i], rest[p]), None => rest[i] }).collect::<Vec<_>>();
        let n = rest.len();
        Poser { parent, rest, t: rest_local.clone(), rest_local, q: vec![QID; n] }
    }
    pub fn len(&self) -> usize { self.q.len() }
    pub fn reset(&mut self) {
        for q in &mut self.q { *q = QID; }
        self.t.clone_from(&self.rest_local);
    }
    pub fn world_quat(&self, i: usize) -> Quat {
        let mut q = self.q[i];
        let mut p = self.parent[i];
        while let Some(j) = p { q = quat_mul(self.q[j], q); p = self.parent[j]; }
        q
    }
    pub fn world_pos(&self, i: usize) -> V3 {
        match self.parent[i] {
            None => self.t[i],
            Some(p) => add(self.world_pos(p), quat_rotate(self.world_quat(p), self.t[i])),
        }
    }
    /// All world transforms at once (bones are ordered parents first).
    pub fn world_all(&self) -> (Vec<Quat>, Vec<V3>) {
        let n = self.len();
        let mut wq = vec![QID; n];
        let mut wp = vec![[0.0; 3]; n];
        for i in 0..n {
            match self.parent[i] {
                None => { wq[i] = self.q[i]; wp[i] = self.t[i]; }
                Some(p) => { wq[i] = quat_mul(wq[p], self.q[i]); wp[i] = add(wp[p], quat_rotate(wq[p], self.t[i])); }
            }
        }
        (wq, wp)
    }
    /// Local rotation from Euler degrees (pitch, yaw, roll; XYZ order).
    pub fn rotate(&mut self, i: usize, pitch: f64, yaw: f64, roll: f64) {
        self.q[i] = euler_xyz(pitch * D2R, yaw * D2R, roll * D2R);
    }
    /// Multiply an extra local rotation (axis in the bone's frame).
    pub fn turn(&mut self, i: usize, axis: V3, deg: f64) {
        self.q[i] = quat_mul(self.q[i], quat_axis_angle(axis, deg * D2R));
    }
    /// Set the local rotation so the world rotation becomes `q`.
    pub fn set_world(&mut self, i: usize, q: Quat, parent_world: Quat) {
        self.q[i] = quat_mul(quat_conj(parent_world), q);
    }
    /// World position of a point rigidly attached to bone `i`.
    pub fn carried(&self, i: usize, rest_point: V3) -> V3 {
        add(quat_rotate(self.world_quat(i), sub(rest_point, self.rest[i])), self.world_pos(i))
    }
}

/// three.js Quaternion.setFromRotationMatrix for a row-major 3x3 m[r][c].
pub fn quat_from_mat(m: [[f64; 3]; 3]) -> Quat {
    let (m11, m12, m13) = (m[0][0], m[0][1], m[0][2]);
    let (m21, m22, m23) = (m[1][0], m[1][1], m[1][2]);
    let (m31, m32, m33) = (m[2][0], m[2][1], m[2][2]);
    let trace = m11 + m22 + m33;
    if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s]
    } else if m11 > m22 && m11 > m33 {
        let s = 2.0 * (1.0 + m11 - m22 - m33).sqrt();
        [0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s]
    } else if m22 > m33 {
        let s = 2.0 * (1.0 + m22 - m11 - m33).sqrt();
        [(m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s]
    } else {
        let s = 2.0 * (1.0 + m33 - m11 - m22).sqrt();
        [(m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s]
    }
}

const X: V3 = [1.0, 0.0, 0.0];

/// Rotation taking frame (rest_dir, rest_normal) onto (new_dir, new_normal):
/// direction exact, normal as close as possible.
pub fn align_quat(rest_dir: V3, rest_normal: V3, new_dir: V3, new_normal: V3) -> Quat {
    let basis = |d: V3, n: V3| {
        let e1 = norm(d);
        let mut e2 = sub(n, scale(e1, dot(n, e1)));
        if dot(e2, e2) < 1e-10 {
            let base = if e1[0].abs() < 0.9 { X } else { [0.0, 1.0, 0.0] };
            e2 = sub(base, scale(e1, dot(e1, X)));
        }
        let e2 = norm(e2);
        [e1, e2, cross(e1, e2)]
    };
    let a = basis(rest_dir, rest_normal);
    let b = basis(new_dir, new_normal);
    let mut m = [[0.0; 3]; 3];
    for r in 0..3 { for c in 0..3 { m[r][c] = (0..3).map(|k| b[k][r] * a[k][c]).sum(); } }
    quat_from_mat(m)
}

pub struct Ik { pub joint: V3, pub end: V3, pub clamped: bool, pub reach: f64 }

/// Two-bone IK; `pole` points where the joint bends.
pub fn two_bone(root: V3, target: V3, l1: f64, l2: f64, pole: V3) -> Ik {
    let dv = sub(target, root);
    let raw = len(dv);
    let max = (l1 + l2) * 0.9995;
    let min = (l1 - l2).abs() + 1e-4;
    let clamped = raw > max || raw < min;
    let d = clamp(raw, min, max);
    let dir = norm(dv);
    let a = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
    let h = (l1 * l1 - a * a).max(0.0).sqrt();
    let p = norm(sub(pole, scale(dir, dot(pole, dir))));
    Ik { joint: add(add(root, scale(dir, a)), scale(p, h)), end: add(root, scale(dir, d)), clamped, reach: raw / (l1 + l2) }
}
