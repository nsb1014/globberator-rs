//! Clip sampling and linear-blend skinning (world-aligned rest frames).
use crate::clip::Clip;
use crate::pose::Poser;
use gb_core::math::*;
use gb_rig::Asset;
use rayon::prelude::*;

/// World rotations and positions of every bone at time t of a clip (None = rest).
pub fn pose_at(asset: &Asset, clip: Option<&Clip>, t: f64) -> (Vec<Quat>, Vec<V3>) {
    let mut p = Poser::new(asset);
    if let Some(c) = clip { c.sample(t, &mut p.q, &mut p.t); }
    p.world_all()
}

/// Skin the rest positions (and normals) with world bone transforms.
pub fn skin_vertices(asset: &Asset, wq: &[Quat], wp: &[V3]) -> (Vec<f32>, Vec<f32>) {
    let n = asset.vertex_count();
    let mats: Vec<([f64; 9], V3)> = wq.iter().zip(wp).zip(&asset.bones).map(|((q, p), b)| {
        let m = quat_to_mat3(*q);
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
