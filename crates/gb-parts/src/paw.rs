//! Digitigrade (canine) paw: four bunched digits arching onto their pads and a
//! wide metacarpal pad behind them. Paw-local space at size 1 (x lateral, y up,
//! z forward) relative to the terminal joint; the sole is 0.06 below it.
use crate::PartOut;
use gb_clay::{Prim, Ring};
use gb_core::{json, math::*};
use serde_json::Value;

const SOLE: f64 = -0.06;
const PAD_TONE: f64 = 0.36;
const BODY: [([f64; 3], [f64; 2]); 4] = [
    ([0.0, 0.022, -0.012], [0.033, 0.03]),
    ([0.0, -0.008, 0.012], [0.046, 0.036]),
    ([0.0, -0.026, 0.04], [0.058, 0.033]),
    ([0.0, -0.031, 0.066], [0.054, 0.027]),
];
/// (lateral offset, forward reach, knuckle lift), medial to lateral (left paw).
const DIGITS: [(f64, f64, f64); 4] = [(-0.046, 0.1, 0.0), (-0.016, 0.122, 0.004), (0.016, 0.122, 0.004), (0.046, 0.1, 0.0)];

pub struct TipCtx<'a> { pub side: f64, pub suffix: &'a str, pub origin: V3, pub bone: &'a str, pub forward: Option<V3>, pub up: Option<V3>, pub scale: Option<f64> }

pub fn paw_digitigrade(ctx: &TipCtx, params: &Value) -> PartOut {
    let size = 1.15 * json::f(params, "size", 1.0) * ctx.scale.unwrap_or(1.0);
    let side = ctx.side;
    let fwd = norm(ctx.forward.unwrap_or([0.0, 0.0, 1.0]));
    let up = norm(ctx.up.unwrap_or([0.0, 1.0, 0.0]));
    let lat = norm(cross(up, fwd));
    let dir = |p: [f64; 3]| add(scale(lat, p[0] * side), add(scale(up, p[1]), scale(fwd, p[2])));
    let w = |p: [f64; 3]| add(ctx.origin, scale(dir(p), size));
    let axes = [scale(lat, side), up, fwd];
    let bone = ctx.bone;
    let tag = format!("paw{}", ctx.suffix);
    let mut out = PartOut::default();

    let pts: Vec<V3> = BODY.iter().map(|(p, _)| w(*p)).collect();
    let rings = BODY.iter().enumerate().map(|(i, (_, [bw, bh]))| {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(pts.len() - 1)];
        let n = norm(sub(b, a));
        let ax = norm(cross(up, n));
        Ring { c: pts[i], n, a: ax, ra: bw * size, b: cross(n, ax), rb: bh * size }
    }).collect();
    out.primitives.push(Prim::loft(rings).bone(bone).blend(0.022 * size).tag(&tag));
    out.primitives.push(Prim::ellipsoid(w([0.0, SOLE + 0.013, 0.036]), axes, [0.04 * size, 0.013 * size, 0.026 * size])
        .bone(bone).blend(0.012 * size).tag(&tag).tone(Some(PAD_TONE)));
    for (x, reach, lift) in DIGITS {
        let base = [x * 0.85, -0.022, reach - 0.07];
        let knuckle = [x * 0.95, -0.012 + lift, reach - 0.038];
        let tip = [x, SOLE + 0.017, reach - 0.004];
        out.primitives.push(Prim::round_cone(w(base), w(knuckle), 0.022 * size, 0.021 * size).bone(bone).blend(0.016 * size).tag(&tag));
        out.primitives.push(Prim::round_cone(w(knuckle), w(tip), 0.021 * size, 0.018 * size).bone(bone).blend(0.01 * size).tag(&tag));
        out.primitives.push(Prim::ellipsoid(w([x, SOLE + 0.01, reach - 0.01]), axes, [0.016 * size, 0.01 * size, 0.017 * size])
            .bone(bone).blend(0.008 * size).tag(&tag).tone(Some(PAD_TONE)));
    }
    // The library card publishes the toggle as a whole-number control,
    // while existing recipes may use a boolean.
    let dewclaw = params.get("dewclaw").and_then(|value| {
        value.as_bool().or_else(|| value.as_f64().map(|n| n >= 0.5))
    }).unwrap_or(false);
    if dewclaw {
        out.primitives.push(Prim::round_cone(w([-0.04, 0.03, 0.0]), w([-0.048, 0.006, 0.026]), 0.013 * size, 0.01 * size).bone(bone).blend(0.01 * size).tag(&tag));
    }
    out.contacts.push(("heel".into(), w([0.0, SOLE, 0.036])));
    out.contacts.push(("toe".into(), w([0.0, SOLE, 0.112])));
    out
}
