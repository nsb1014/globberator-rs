//! 3x3 matrices and rigid transforms for the animator, with the same
//! conventions as Blender's mathutils (column vectors, `a * b` applies b first).
use gb_core::math::*;

/// Row-major 3x3 matrix: m[r][c].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct M3(pub [[f64; 3]; 3]);

pub const I3: M3 = M3([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
pub const UPV: V3 = [0.0, 1.0, 0.0];
pub const RIGHTV: V3 = [1.0, 0.0, 0.0];
pub const BACKV: V3 = [0.0, 0.0, 1.0];
pub const ZERO: V3 = [0.0, 0.0, 0.0];

impl M3 {
    pub fn mul(&self, o: &M3) -> M3 {
        let mut r = [[0.0; 3]; 3];
        for i in 0..3 { for j in 0..3 { r[i][j] = (0..3).map(|k| self.0[i][k] * o.0[k][j]).sum(); } }
        M3(r)
    }
    pub fn mv(&self, v: V3) -> V3 {
        let m = &self.0;
        [m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2], m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2], m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]]
    }
    pub fn t(&self) -> M3 {
        let m = &self.0;
        M3([[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]])
    }
    pub fn col(&self, c: usize) -> V3 { [self.0[0][c], self.0[1][c], self.0[2][c]] }
    /// Matrix with the given columns.
    pub fn from_cols(a: V3, b: V3, c: V3) -> M3 { M3([[a[0], b[0], c[0]], [a[1], b[1], c[1]], [a[2], b[2], c[2]]]) }
    pub fn diag(a: f64, b: f64, c: f64) -> M3 { M3([[a, 0.0, 0.0], [0.0, b, 0.0], [0.0, 0.0, c]]) }
    pub fn det(&self) -> f64 {
        let m = &self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }
    /// Inverse (zero matrix when singular, as mathutils' inverted_safe falls back).
    pub fn inv(&self) -> M3 {
        let m = &self.0;
        let d = self.det();
        if d.abs() < 1e-300 { return I3; }
        let i = 1.0 / d;
        M3([
            [(m[1][1] * m[2][2] - m[1][2] * m[2][1]) * i, (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * i, (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * i],
            [(m[1][2] * m[2][0] - m[1][0] * m[2][2]) * i, (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * i, (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * i],
            [(m[1][0] * m[2][1] - m[1][1] * m[2][0]) * i, (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * i, (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * i],
        ])
    }
    pub fn is_identity(&self) -> bool { *self == I3 }
    /// Unit quaternion [x, y, z, w] of a rotation matrix.
    pub fn to_quat(&self) -> Quat {
        let m = &self.0;
        let tr = m[0][0] + m[1][1] + m[2][2];
        let q = if tr > 0.0 {
            let s = 0.5 / (tr + 1.0).sqrt();
            [(m[2][1] - m[1][2]) * s, (m[0][2] - m[2][0]) * s, (m[1][0] - m[0][1]) * s, 0.25 / s]
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = 2.0 * (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt();
            [0.25 * s, (m[0][1] + m[1][0]) / s, (m[0][2] + m[2][0]) / s, (m[2][1] - m[1][2]) / s]
        } else if m[1][1] > m[2][2] {
            let s = 2.0 * (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt();
            [(m[0][1] + m[1][0]) / s, 0.25 * s, (m[1][2] + m[2][1]) / s, (m[0][2] - m[2][0]) / s]
        } else {
            let s = 2.0 * (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt();
            [(m[0][2] + m[2][0]) / s, (m[1][2] + m[2][1]) / s, 0.25 * s, (m[1][0] - m[0][1]) / s]
        };
        quat_normalize(q)
    }
    pub fn from_quat(q: Quat) -> M3 {
        let m = quat_to_mat3(q); // column-major
        M3([[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]])
    }
    /// Orthonormal part (columns normalised), as Matrix.normalized().
    pub fn normalized(&self) -> M3 { M3::from_cols(norm(self.col(0)), norm(self.col(1)), norm(self.col(2))) }
}

/// Rotation by `angle` radians about `axis` (normalised here).
pub fn rot(axis: V3, angle: f64) -> M3 {
    let a = norm(axis);
    if len(axis) < 1e-300 { return I3; }
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    let [x, y, z] = a;
    M3([
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ])
}

/// YXZ Euler basis: Ry * Rx * Rz.
pub fn euler(x: f64, y: f64, z: f64) -> M3 { rot(UPV, y).mul(&rot(RIGHTV, x)).mul(&rot(BACKV, z)) }

/// Angle between two vectors (radians); `fallback` for a zero vector.
pub fn angle(a: V3, b: V3) -> f64 {
    let (la, lb) = (len(a), len(b));
    if la < 1e-300 || lb < 1e-300 { return 0.0; }
    clamp(dot(a, b) / (la * lb), -1.0, 1.0).acos()
}

/// Shortest rotation carrying unit `a` onto unit `b`.
pub fn arc(a: V3, b: V3) -> M3 {
    let d = dot(a, b);
    if d > 0.99999 { return I3; }
    if d < -0.99999 {
        let mut axis = cross(a, RIGHTV);
        if len(axis) < 1e-4 { axis = cross(a, UPV); }
        return rot(norm(axis), std::f64::consts::PI);
    }
    rot(norm(cross(a, b)), clamp(d, -1.0, 1.0).acos())
}

/// Quaternion rotating `a` to `b` (mathutils rotation_difference).
pub fn rotation_difference(a: V3, b: V3) -> Quat { quat_from_unit_vectors(norm(a), norm(b)) }

/// Slerp between two rotation matrices.
pub fn mix(a: &M3, b: &M3, w: f64) -> M3 { M3::from_quat(quat_slerp(a.to_quat(), b.to_quat(), w)) }

pub fn smooth(t: f64) -> f64 { t * t * (3.0 - 2.0 * t) }
pub fn move_toward(a: f64, b: f64, d: f64) -> f64 { if (b - a).abs() <= d { b } else { a + d.copysign(b - a) } }
pub fn neg(a: V3) -> V3 { [-a[0], -a[1], -a[2]] }
pub fn len2(a: V3) -> f64 { dot(a, a) }
/// Vector rejected from unit `axis`.
pub fn reject(v: V3, axis: V3) -> V3 { sub(v, scale(axis, dot(v, axis))) }
/// Normalised, or zero for a zero vector (mathutils normalized()).
pub fn unit(v: V3) -> V3 { let l = len(v); if l < 1e-300 { ZERO } else { scale(v, 1.0 / l) } }

/// Rigid transform: basis b (may include scale) and origin o.
#[derive(Clone, Copy, Debug)]
pub struct X { pub b: M3, pub o: V3 }

impl Default for X { fn default() -> Self { X { b: I3, o: ZERO } } }

impl X {
    pub fn new(b: M3, o: V3) -> Self { X { b, o } }
    pub fn then(&self, other: &X) -> X { X { b: self.b.mul(&other.b), o: add(self.b.mv(other.o), self.o) } }
    pub fn apply(&self, v: V3) -> V3 { add(self.b.mv(v), self.o) }
    pub fn inv(&self) -> X { let bi = self.b.inv(); X { b: bi, o: neg(bi.mv(self.o)) } }
}

/// two_span: the joint of a two-segment chain from root along `axis` at `distance`.
pub fn two_span(root: V3, axis: V3, distance: f64, lengths: (f64, f64), hint: V3) -> V3 {
    let (a, b) = lengths;
    let mut pole = reject(hint, axis);
    if len2(pole) < 1e-10 { pole = reject(RIGHTV, axis); }
    if len2(pole) < 1e-10 { pole = reject(UPV, axis); }
    let along = (a * a - b * b + distance * distance) / (2.0 * distance);
    let bend = (a * a - along * along).max(0.0).sqrt();
    add(add(root, scale(axis, along)), scale(unit(pole), bend))
}
