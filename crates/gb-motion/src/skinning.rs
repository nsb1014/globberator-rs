//! Clip sampling and linear-blend skinning (world-aligned rest frames).
use crate::clip::Clip;
use crate::pose::Poser;
use gb_core::math::*;
use gb_rig::Asset;
use rayon::prelude::*;

/// World linear maps (column-major 3x3, rotation and scale) and positions of
/// every bone at time t of a clip (None = rest).
pub fn pose_at(asset: &Asset, clip: Option<&Clip>, t: f64) -> (Vec<[f64; 9]>, Vec<V3>) {
    let mut p = Poser::new(asset);
    let mut sc = vec![[1.0; 3]; p.len()];
    if let Some(c) = clip { c.sample(t, &mut p.q, &mut p.t, &mut sc); }
    let n = p.len();
    let mut wm = vec![[0.0; 9]; n];
    let mut wp = vec![[0.0; 3]; n];
    let mul = |a: &[f64; 9], b: &[f64; 9]| -> [f64; 9] {
        let mut r = [0.0; 9];
        for c in 0..3 { for rr in 0..3 { r[3 * c + rr] = (0..3).map(|k| a[3 * k + rr] * b[3 * c + k]).sum(); } }
        r
    };
    let mv = |a: &[f64; 9], v: V3| -> V3 { [a[0] * v[0] + a[3] * v[1] + a[6] * v[2], a[1] * v[0] + a[4] * v[1] + a[7] * v[2], a[2] * v[0] + a[5] * v[1] + a[8] * v[2]] };
    for i in 0..n {
        let r = quat_to_mat3(p.q[i]);
        let s = sc[i];
        let local = [r[0] * s[0], r[1] * s[0], r[2] * s[0], r[3] * s[1], r[4] * s[1], r[5] * s[1], r[6] * s[2], r[7] * s[2], r[8] * s[2]];
        match p.parent[i] {
            None => { wm[i] = local; wp[i] = p.t[i]; }
            Some(q) => { wm[i] = mul(&wm[q], &local); wp[i] = add(wp[q], mv(&wm[q], p.t[i])); }
        }
    }
    (wm, wp)
}

/// Skin the rest positions (and normals) with world bone transforms.
pub fn skin_vertices(asset: &Asset, wm: &[[f64; 9]], wp: &[V3]) -> (Vec<f32>, Vec<f32>) {
    let n = asset.vertex_count();
    let mats: Vec<([f64; 9], V3)> = wm.iter().zip(wp).zip(&asset.bones).map(|((m, p), b)| {
        let m = *m;
        // x' = R (x - rest) + p
        let rr = [m[0] * b.rest[0] + m[3] * b.rest[1] + m[6] * b.rest[2], m[1] * b.rest[0] + m[4] * b.rest[1] + m[7] * b.rest[2], m[2] * b.rest[0] + m[5] * b.rest[1] + m[8] * b.rest[2]];
        (m, sub(*p, rr))
    }).collect();
    let out: Vec<([f32; 3], [f32; 3])> = (0..n).into_par_iter().map(|v| {
        let x = [asset.positions[3 * v] as f64, asset.positions[3 * v + 1] as f64, asset.positions[3 * v + 2] as f64];
        let nn = [asset.normals[3 * v] as f64, asset.normals[3 * v + 1] as f64, asset.normals[3 * v + 2] as f64];
        let (mut px, mut nx) = ([0.0; 3], [0.0; 3]);
        for k in 0..4 {
            let w = asset.skin_weight[4 * v + k] as f64;
            if w == 0.0 { continue; }
            let (m, t) = &mats[asset.skin_index[4 * v + k] as usize];
            for r in 0..3 {
                px[r] += w * (m[r] * x[0] + m[3 + r] * x[1] + m[6 + r] * x[2] + t[r]);
                nx[r] += w * (m[r] * nn[0] + m[3 + r] * nn[1] + m[6 + r] * nn[2]);
            }
        }
        let nu = norm(nx);
        (px.map(|c| c as f32), nu.map(|c| c as f32))
    }).collect();
    let mut pos = Vec::with_capacity(3 * n);
    let mut nor = Vec::with_capacity(3 * n);
    for (p, q) in out { pos.extend_from_slice(&p); nor.extend_from_slice(&q); }
    (pos, nor)
}
