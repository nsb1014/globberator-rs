pub type V3 = [f64; 3];

#[inline] pub fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
#[inline] pub fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
#[inline] pub fn scale(a: V3, s: f64) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
#[inline] pub fn dot(a: V3, b: V3) -> f64 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
#[inline] pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline] pub fn len(a: V3) -> f64 { hypot3(a[0], a[1], a[2]) }
/// Unit vector; a zero vector divides by 1 (as the JS reference does).
#[inline] pub fn norm(a: V3) -> V3 {
    let l = len(a);
    let l = if l == 0.0 { 1.0 } else { l };
    [a[0] / l, a[1] / l, a[2] / l]
}
#[inline] pub fn lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }
#[inline] pub fn lerp3(a: V3, b: V3, t: f64) -> V3 { [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)] }
#[inline] pub fn hypot2(a: f64, b: f64) -> f64 { (a * a + b * b).sqrt() }
#[inline] pub fn hypot3(a: f64, b: f64, c: f64) -> f64 { (a * a + b * b + c * c).sqrt() }
/// `Math.sign`: 0 for 0.
#[inline] pub fn sgn(x: f64) -> f64 { if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 } }
#[inline] pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 { x.max(lo).min(hi) }
pub const D2R: f64 = std::f64::consts::PI / 180.0;

#[inline] pub fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Unit quaternion [x, y, z, w].
pub type Quat = [f64; 4];
pub const QID: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn quat_axis_angle(axis: V3, angle: f64) -> Quat {
    let a = norm(axis);
    let s = (angle / 2.0).sin();
    [a[0] * s, a[1] * s, a[2] * s, (angle / 2.0).cos()]
}
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
pub fn quat_conj(q: Quat) -> Quat { [-q[0], -q[1], -q[2], q[3]] }
pub fn quat_rotate(q: Quat, v: V3) -> V3 {
    // v + 2w(u×v) + 2u×(u×v)
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}
pub fn quat_normalize(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l == 0.0 { QID } else { [q[0] / l, q[1] / l, q[2] / l, q[3] / l] }
}
/// Shortest rotation taking unit vector a onto unit vector b (three.js setFromUnitVectors).
pub fn quat_from_unit_vectors(a: V3, b: V3) -> Quat {
    let mut r = dot(a, b) + 1.0;
    let q = if r < 1e-8 {
        r = 0.0;
        if a[0].abs() > a[2].abs() { [-a[1], a[0], 0.0, r] } else { [0.0, -a[2], a[1], r] }
    } else {
        let c = cross(a, b);
        [c[0], c[1], c[2], r]
    };
    quat_normalize(q)
}
pub fn quat_slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let mut b = b;
    let mut c = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if c < 0.0 { b = [-b[0], -b[1], -b[2], -b[3]]; c = -c; }
    if c > 0.9995 {
        return quat_normalize([lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t), lerp(a[3], b[3], t)]);
    }
    let th = c.acos();
    let s = th.sin();
    let wa = ((1.0 - t) * th).sin() / s;
    let wb = (t * th).sin() / s;
    [a[0] * wa + b[0] * wb, a[1] * wa + b[1] * wb, a[2] * wa + b[2] * wb, a[3] * wa + b[3] * wb]
}
/// Rotation matrix (column-major 3x3) from a quaternion.
pub fn quat_to_mat3(q: Quat) -> [f64; 9] {
    let [x, y, z, w] = q;
    [
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w),
        2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w),
        2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y),
    ]
}

/// Round to `digits` significant digits (to keep op results free of float noise).
pub fn round_sig(x: f64, digits: i32) -> f64 {
    if x == 0.0 || !x.is_finite() { return x; }
    let p = digits - 1 - x.abs().log10().floor() as i32;
    let m = 10f64.powi(p);
    (x * m).round() / m
}
pub fn round_dp(x: f64, dp: i32) -> f64 {
    let m = 10f64.powi(dp);
    (x * m).round() / m
}
