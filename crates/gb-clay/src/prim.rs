//! Signed-distance primitives. Each is negative inside, accurate near the
//! surface and correctly signed elsewhere.
use gb_core::math::*;
use std::sync::Arc;

const EPS: f64 = 1e-9;

#[derive(Clone, Copy, Debug)]
pub struct Bounds { pub min: V3, pub max: V3 }
impl Bounds {
    pub fn padded(min: V3, max: V3, pad: f64) -> Self {
        Bounds { min: [min[0] - pad, min[1] - pad, min[2] - pad], max: [max[0] + pad, max[1] + pad, max[2] + pad] }
    }
    #[inline] pub fn contains(&self, p: V3, pad: f64) -> bool {
        !(p[0] < self.min[0] - pad || p[1] < self.min[1] - pad || p[2] < self.min[2] - pad
            || p[0] > self.max[0] + pad || p[1] > self.max[1] + pad || p[2] > self.max[2] + pad)
    }
}

#[derive(Clone, Debug)]
pub struct Ring { pub c: V3, pub n: V3, pub a: V3, pub ra: f64, pub b: V3, pub rb: f64 }

/// A surface spanning several bones (the trunk): position -> [(bone, weight)].
pub type BoneWeights = Arc<dyn Fn(V3) -> Vec<(String, f64)> + Send + Sync>;
pub type CustomSdf = Arc<dyn Fn(V3) -> f64 + Send + Sync>;

#[derive(Clone)]
pub enum Owner { Bone(String), Weights(BoneWeights), None }

#[derive(Clone)]
pub enum Shape {
    RoundCone { a: V3, b: V3, r1: f64, r2: f64, ba: V3, l2: f64, rr: f64, a2: f64, il2: f64 },
    Ellipsoid { center: V3, axes: [V3; 3], radii: V3 },
    Loft { rings: Vec<Ring> },
    Custom(CustomSdf),
}

#[derive(Clone)]
pub struct Prim {
    pub shape: Shape,
    pub bounds: Bounds,
    pub blend: f64,
    pub tone: Option<f64>,
    pub owner: Owner,
    pub tag: String,
    pub subtract: bool,
    /// Clay group: 0 is the base (body, head and the parts on them); each
    /// appendage, with what is mounted on it, is its own group and joins the
    /// rest only through its `Join` (see `field::Join`).
    pub group: u32,
}

impl Prim {
    fn new(shape: Shape, bounds: Bounds) -> Self {
        Prim { shape, bounds, blend: 0.0, tone: None, owner: Owner::None, tag: String::new(), subtract: false, group: 0 }
    }
    pub fn blend(mut self, k: f64) -> Self { self.blend = k; self }
    pub fn tone(mut self, t: Option<f64>) -> Self { self.tone = t; self }
    pub fn bone(mut self, b: &str) -> Self { self.owner = Owner::Bone(b.to_string()); self }
    pub fn weights(mut self, w: BoneWeights) -> Self { self.owner = Owner::Weights(w); self }
    pub fn tag(mut self, t: &str) -> Self { self.tag = t.to_string(); self }
    pub fn bone_name(&self) -> Option<&str> { if let Owner::Bone(b) = &self.owner { Some(b) } else { None } }
    pub fn kind(&self) -> &'static str {
        match self.shape { Shape::RoundCone { .. } => "roundCone", Shape::Ellipsoid { .. } => "ellipsoid", Shape::Loft { .. } => "loft", Shape::Custom(_) => "custom" }
    }

    /// Capsule whose radius varies linearly from r1 at a to r2 at b (exact).
    pub fn round_cone(a: V3, b: V3, r1: f64, r2: f64) -> Self {
        let ba = sub(b, a);
        let l2 = dot(ba, ba);
        let rr = r1 - r2;
        let a2 = l2 - rr * rr;
        let il2 = 1.0 / l2.max(EPS);
        let r = r1.max(r2);
        let bounds = Bounds::padded(
            [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])], r);
        Prim::new(Shape::RoundCone { a, b, r1, r2, ba, l2, rr, a2, il2 }, bounds)
    }

    /// Oriented ellipsoid, bounded approximation k0(k0-1)/k1.
    pub fn ellipsoid(center: V3, axes: [V3; 3], radii: V3) -> Self {
        let [u, v, w] = axes;
        let ext: Vec<f64> = (0..3).map(|i| ((u[i] * radii[0]).powi(2) + (v[i] * radii[1]).powi(2) + (w[i] * radii[2]).powi(2)).sqrt()).collect();
        let bounds = Bounds::padded(
            [center[0] - ext[0], center[1] - ext[1], center[2] - ext[2]],
            [center[0] + ext[0], center[1] + ext[1], center[2] + ext[2]], 0.0);
        Prim::new(Shape::Ellipsoid { center, axes, radii }, bounds)
    }

    /// Generalised cylinder through elliptical rings with flat end caps.
    pub fn loft(rings: Vec<Ring>) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for r in &rings {
            for k in 0..3 {
                let e = hypot2(r.a[k] * r.ra, r.b[k] * r.rb);
                min[k] = min[k].min(r.c[k] - e);
                max[k] = max[k].max(r.c[k] + e);
            }
        }
        Prim::new(Shape::Loft { rings }, Bounds::padded(min, max, 0.0))
    }

    pub fn custom(sdf: CustomSdf, min: V3, max: V3) -> Self {
        Prim::new(Shape::Custom(sdf), Bounds::padded(min, max, 0.0))
    }

    #[inline]
    pub fn sdf(&self, p: V3) -> f64 {
        match &self.shape {
            Shape::RoundCone { a, r1, r2, ba, l2, rr, a2, il2, .. } => {
                let pa = sub(p, *a);
                let yv = dot(pa, *ba);
                let zv = yv - l2;
                let q = sub(scale(pa, *l2), scale(*ba, yv));
                let x2 = dot(q, q);
                let y2 = yv * yv * l2;
                let z2 = zv * zv * l2;
                let k = sgn(*rr) * rr * rr * x2;
                if sgn(zv) * a2 * z2 > k { return (x2 + z2).sqrt() * il2 - r2; }
                if sgn(yv) * a2 * y2 < k { return (x2 + y2).sqrt() * il2 - r1; }
                ((x2 * a2 * il2).sqrt() + yv * rr) * il2 - r1
            }
            Shape::Ellipsoid { center, axes, radii } => {
                let d = sub(p, *center);
                let (lu, lv, lw) = (dot(d, axes[0]), dot(d, axes[1]), dot(d, axes[2]));
                let [ra, rb, rc] = *radii;
                let k0 = hypot3(lu / ra, lv / rb, lw / rc);
                let k1 = hypot3(lu / (ra * ra), lv / (rb * rb), lw / (rc * rc));
                if k1 < EPS { return -ra.min(rb).min(rc); }
                k0 * (k0 - 1.0) / k1
            }
            Shape::Loft { rings } => loft_sdf(rings, p),
            Shape::Custom(f) => f(p),
        }
    }
}

#[inline]
fn ellipse(u: f64, v: f64, a: f64, b: f64) -> f64 {
    let k0 = hypot2(u / a, v / b);
    let k1 = hypot2(u / (a * a), v / (b * b));
    if k1 < EPS { return -a.min(b); }
    k0 * (k0 - 1.0) / k1
}

fn loft_sdf(rings: &[Ring], p: V3) -> f64 {
    let n = rings.len();
    let sv = |i: usize| dot(sub(p, rings[i].c), rings[i].n);
    let mut best = f64::INFINITY;
    let s_first = sv(0);
    let mut s0 = s_first;
    let mut s_last = s_first;
    for i in 0..n - 1 {
        let s1 = sv(i + 1);
        s_last = s1;
        if !(s0 < 0.0 || s1 >= 0.0) {
            let t = s0 / (s0 - s1);
            let mt = 1.0 - t;
            let (r0, r1) = (&rings[i], &rings[i + 1]);
            let c = [r0.c[0] * mt + r1.c[0] * t, r0.c[1] * mt + r1.c[1] * t, r0.c[2] * mt + r1.c[2] * t];
            let d = sub(p, c);
            let ax = [r0.a[0] * mt + r1.a[0] * t, r0.a[1] * mt + r1.a[1] * t, r0.a[2] * mt + r1.a[2] * t];
            let bx = [r0.b[0] * mt + r1.b[0] * t, r0.b[1] * mt + r1.b[1] * t, r0.b[2] * mt + r1.b[2] * t];
            let u = d[0] * ax[0] + d[1] * ax[1] + d[2] * ax[2];
            let v = d[0] * bx[0] + d[1] * bx[1] + d[2] * bx[2];
            let e = ellipse(u, v, r0.ra * mt + r1.ra * t, r0.rb * mt + r1.rb * t);
            if e < best { best = e; }
        }
        s0 = s1;
    }
    let cap = |i: usize, axial: f64| {
        let r = &rings[i];
        let d = sub(p, r.c);
        let dr = ellipse(dot(d, r.a), dot(d, r.b), r.ra, r.rb);
        if dr < 0.0 { dr.max(axial) } else { hypot2(dr, axial) }
    };
    if s_first < 0.0 { best = best.min(cap(0, -s_first)); }
    if s_last >= 0.0 { best = best.min(cap(n - 1, s_last)); }
    best
}
