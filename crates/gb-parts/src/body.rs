//! Trunk generators: one loft whose surface is shared across the spine bones.
use gb_clay::{BoneWeights, Prim, Ring};
use gb_core::{json, linspace, math::*, Pchip, Spine};
use serde_json::Value;

pub fn spine_body(spine: &Spine, weights: BoneWeights, params: &Value) -> Prim {
    let rows: Vec<Vec<f64>> = spine.stations.iter().map(|s| vec![s.y, s.z, s.w, s.h]).collect();
    let f = Pchip::new(&spine.arc, &rows);
    let l = spine.length();
    let n = json::f_or(params, "samples", 64.0) as usize;
    let rings = linspace(0.0, l, n).into_iter().map(|t| {
        let v = f.eval(t);
        let p2 = f.eval(l.min(t + 1e-3));
        let p1 = f.eval(0f64.max(t - 1e-3));
        let nn = norm([0.0, p2[0] - p1[0], p2[1] - p1[1]]);
        let a = [1.0, 0.0, 0.0];
        Ring { c: [0.0, v[0], v[1]], n: nn, a, ra: v[2], b: cross(nn, a), rb: v[3] }
    }).collect::<Vec<Ring>>();
    // Round the open ends (a flat cut shows wherever no head or tail covers them).
    let rings = if json::b(params, "caps") == Some(false) { rings } else { cap_ends(rings) };
    Prim::loft(rings).tag("body").blend(json::f_or(params, "blend", 0.0)).weights(weights)
}

/// Add elliptical end caps to a loft: rings shrink as sqrt(1 - s^2) over
/// a length equal to the end ring's smaller radius.
pub fn cap_ends(rings: Vec<Ring>) -> Vec<Ring> {
    let k = 6;
    let cap = |r: &Ring, dir: f64| -> Vec<Ring> {
        let l = r.ra.min(r.rb);
        (1..=k).map(|i| {
            let s = 0.97 * i as f64 / k as f64;
            let f = (1.0 - s * s).sqrt();
            Ring { c: add(r.c, scale(r.n, dir * l * s)), n: r.n, a: r.a, ra: (r.ra * f).max(1e-4), b: r.b, rb: (r.rb * f).max(1e-4) }
        }).collect()
    };
    let (first, last) = (rings[0].clone(), rings[rings.len() - 1].clone());
    let mut out: Vec<Ring> = cap(&first, -1.0).into_iter().rev().collect();
    out.extend(rings);
    out.extend(cap(&last, 1.0));
    out
}

/// Rows `[dorsalY, dorsalZ, ventralY, ventralZ, halfBreadth]`, rear to front.
pub fn profile_body(weights: BoneWeights, params: &Value) -> Prim {
    let rows = json::rows(params.get("profile").unwrap_or(&Value::Null));
    let xs: Vec<f64> = (0..rows.len()).map(|i| i as f64).collect();
    let f = Pchip::new(&xs, &rows);
    let n = json::f_or(params, "samples", 82.0) as usize;
    let rings = linspace(0.0, (rows.len() - 1) as f64, n).into_iter().map(|t| {
        let v = f.eval(t);
        let dorsal = [0.0, v[0], v[1]];
        let ventral = [0.0, v[2], v[3]];
        let c = scale(add(dorsal, ventral), 0.5);
        let span = sub(dorsal, ventral);
        let rb = len(span) / 2.0;
        let b = norm(span);
        let a = [1.0, 0.0, 0.0];
        Ring { c, n: cross(a, b), a, ra: v[4], b, rb }
    }).collect();
    Prim::loft(rings).tag("body").blend(json::f_or(params, "blend", 0.0)).weights(weights)
}
