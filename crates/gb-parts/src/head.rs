//! Profile-traced head: a skull defined by side-view contours and a breadth
//! function, plus eyes and nose as inset ellipsoids. Tables are in trace
//! units (image x rearward, image y downward, w half-breadth); `trace.scale`
//! pixels make one creature unit and `trace.origin` lands on the mount.
use crate::PartOut;
use gb_clay::Prim;
use gb_core::{json, math::*, Pchip};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct TraceFrame { pub s: f64, ox: f64, oy: f64, mount: V3, c: f64, sn: f64 }

impl TraceFrame {
    pub fn new(params: &Value, mount: V3, size: f64, pitch: f64) -> Self {
        let tr = params.get("trace").unwrap_or(&Value::Null);
        let h = json::f(tr, "scale", 1.0);
        let o = json::nums(tr.get("origin").unwrap_or(&Value::Null));
        let a = pitch * std::f64::consts::PI / 180.0;
        TraceFrame { s: size / h, ox: o[0], oy: o[1], mount, c: a.cos(), sn: a.sin() }
    }
    pub fn to_world(&self, x: f64, y: f64, w: f64) -> V3 {
        let ly = (self.oy - y) * self.s;
        let lz = (self.ox - x) * self.s;
        [self.mount[0] + w * self.s, self.mount[1] + ly * self.c + lz * self.sn, self.mount[2] - ly * self.sn + lz * self.c]
    }
    pub fn to_trace(&self, p: V3) -> V3 {
        let ly = p[1] - self.mount[1];
        let lz = p[2] - self.mount[2];
        let ry = ly * self.c - lz * self.sn;
        let rz = ly * self.sn + lz * self.c;
        [self.ox - rz / self.s, self.oy - ry / self.s, (p[0] - self.mount[0]).abs() / self.s]
    }
}

pub struct Crease { mouth: Pchip, xmax: f64, center: f64, width: f64, terms: Vec<Vec<f64>> }

pub struct Breadth {
    cross: Pchip,
    crease: Option<Crease>,
    base: f64,
    boosts: Vec<Vec<f64>>,
    bumps: Vec<Vec<f64>>,
    pub xmin: f64,
    pub xmax: f64,
}

impl Breadth {
    pub fn new(params: &Value) -> Self {
        let sections = json::rows(params.get("sections").unwrap_or(&Value::Null));
        let xs: Vec<f64> = sections.iter().map(|s| s[0]).collect();
        let cols: Vec<Vec<f64>> = sections.iter().map(|s| s[1..].to_vec()).collect();
        let cross = Pchip::new(&xs, &cols);
        let crease = params.get("crease").filter(|c| !c.is_null()).map(|c| {
            let line = json::rows(c.get("line").unwrap());
            Crease {
                mouth: Pchip::scalar(&line[0], &line[1]),
                xmax: json::f(c, "xmax", 0.0), center: json::f(c, "center", 0.0), width: json::f(c, "width", 1.0),
                terms: json::rows(c.get("terms").unwrap_or(&Value::Null)),
            }
        });
        let round = params.get("roundness");
        let (base, boosts) = match round {
            Some(r) if !r.is_null() => (json::f(r, "base", 2.0), json::rows(r.get("boosts").unwrap_or(&Value::Null))),
            _ => (2.0, vec![]),
        };
        Breadth { cross, crease, base, boosts, bumps: json::rows(params.get("bumps").unwrap_or(&Value::Null)),
            xmin: xs[0], xmax: *xs.last().unwrap() }
    }
    /// (breadth, top, bottom) at trace (x, y).
    pub fn at(&self, x: f64, y: f64) -> (f64, f64, f64) {
        let mut tbw = [0.0; 3];
        self.cross.eval_into(x, &mut tbw);
        let [top, bottom, width] = tbw;
        let h = clamp((2.0 * y - top - bottom) / (bottom - top), -1.0, 1.0);
        let mut power = self.base;
        for b in &self.boosts { power += b[2] * (-((x - b[0]) / b[1]).powi(2)).exp(); }
        let mut b = width * (1.0 - h.abs().powf(power)).max(0.0).powf(1.0 / power);
        for m in &self.bumps { b += m[2] * (-((x - m[0]) / m[3]).powi(2) - ((y - m[1]) / m[4]).powi(2)).exp(); }
        if let Some(c) = &self.crease {
            if x < c.xmax {
                let crease = y - c.mouth.eval1(x);
                let weight = (-((x - c.center) / c.width).powi(4)).exp();
                let mut t = 0.0;
                for term in &c.terms { t += term[2] * (-((crease + term[0]) / term[1]).powi(2)).exp(); }
                b += weight * t;
            }
        }
        (b.max(0.0), top, bottom)
    }
}

pub struct HeadOut { pub out: PartOut, pub frame: TraceFrame, pub pitch: f64 }

pub fn profile_head(origin: V3, bone: &str, params: &Value) -> HeadOut {
    let size = json::f(params, "size", 1.0);
    let pitch = json::f(params, "pitch", 0.0);
    let frame = TraceFrame::new(params, origin, size, pitch);
    let breadth = Arc::new(Breadth::new(params));
    let s = frame.s;
    let (xmin, xmax) = (breadth.xmin, breadth.xmax);
    let (fr, br) = (frame.clone(), breadth.clone());
    let sdf = Arc::new(move |p: V3| {
        let [x, y, w] = fr.to_trace(p);
        let cx = clamp(x, xmin, xmax);
        let (b, top, bottom) = br.at(cx, y);
        let lateral = w - b;
        let vertical = if y < top { top - y } else if y > bottom { y - bottom } else { -(y - top).min(bottom - y) };
        let axial = (xmin - x).max(x - xmax);
        lateral.max(vertical).max(axial) * s
    });
    let sections = json::rows(params.get("sections").unwrap_or(&Value::Null));
    let (mut min_y, mut max_y, mut max_w) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    for sct in &sections { min_y = min_y.min(sct[1]); max_y = max_y.max(sct[2]); max_w = max_w.max(sct[3]); }
    max_w += 6.0;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for x in [xmin, xmax] { for y in [min_y, max_y] { for w in [-max_w, max_w] {
        let p = frame.to_world(x, y, w);
        for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
    } } }
    let mut out = PartOut::default();
    out.primitives.push(Prim::custom(sdf, lo, hi).bone(bone).blend(json::f(params, "blend", 0.03)).tag("head"));
    let a = pitch * std::f64::consts::PI / 180.0;
    let axes = [[1.0, 0.0, 0.0], [0.0, a.cos(), -a.sin()], [0.0, a.sin(), a.cos()]];
    for feat in json::arr(params, "features") {
        let r = json::nums(feat.get("radii").unwrap_or(&Value::Null));
        let (ax, vt, lt) = (r[0], r[1], r[2]);
        let sides: &[f64] = if json::b(feat, "paired") == Some(true) { &[1.0, -1.0] } else { &[0.0] };
        let (fx, fy) = (json::f(feat, "x", 0.0), json::f(feat, "y", 0.0));
        for &sd in sides {
            let w = if sd != 0.0 { sd * (breadth.at(fx, fy).0 - json::f(feat, "inset", 0.0)) } else { 0.0 };
            out.primitives.push(Prim::ellipsoid(frame.to_world(fx, fy, w), axes, [lt * s, vt * s, ax * s])
                .bone(bone).blend(json::f(feat, "blend", 1.0) * s).tone(json::fo(feat, "tone"))
                .tag(json::s(feat, "name").unwrap_or("")));
        }
    }
    out.pitch = Some(pitch);
    HeadOut { out, frame, pitch }
}
