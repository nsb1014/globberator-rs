//! Skin clay vertices by the primitives that lie closest: influence falls off
//! exponentially with distance beyond the nearest primitive.
use crate::{CLAY_TONE, MAX_INFLUENCES};
use gb_clay::{Join, Owner, Prim};
use anyhow::{anyhow, Result};
use rayon::prelude::*;
use std::collections::HashMap;

pub struct Skin { pub index: Vec<u16>, pub weight: Vec<f32>, pub tones: Vec<f64> }

/// Keep the 4 largest weights (stable by first appearance on ties), normalised.
pub fn write_influences(acc: &[(String, f64)], bone_index: &HashMap<String, usize>, idx: &mut [u16], wt: &mut [f32]) -> Result<()> {
    let mut top: Vec<&(String, f64)> = acc.iter().filter(|(_, w)| *w > 0.0).collect();
    top.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    top.truncate(MAX_INFLUENCES);
    let total: f64 = top.iter().map(|(_, w)| w).sum();
    let total = if total == 0.0 { 1.0 } else { total };
    for (k, (name, w)) in top.iter().enumerate() {
        let i = *bone_index.get(name).ok_or_else(|| anyhow!("weight on unknown bone {name}"))?;
        idx[k] = i as u16;
        wt[k] = (w / total) as f32;
    }
    Ok(())
}

fn accumulate(acc: &mut Vec<(String, f64)>, name: &str, w: f64) {
    if let Some(e) = acc.iter_mut().find(|(n, _)| n == name) { e.1 += w } else { acc.push((name.to_string(), w)) }
}

/// Weights cross between clay groups (the body and each appendage, see
/// `gb_clay::Join`) at the normal falloff only near the appendage's root.
/// Past it, a primitive of another group than the nearest one falls off over
/// `seam` instead (about a voxel): where two surfaces meet in a crease the
/// weights still blend across the crease, but a leg lying a few voxels from
/// the chest no longer pulls the chest with it, nor one leg the other.
pub fn skin_clay(positions: &[f32], prims: &[Prim], joins: &[Join], bone_index: &HashMap<String, usize>, falloff: f64, seam: f64, tone_falloff: f64) -> Result<Skin> {
    let n = positions.len() / 3;
    let reach = 8.0 * falloff;
    let per: Vec<Result<([u16; 4], [f32; 4], f64)>> = (0..n).into_par_iter().map(|v| {
        let p = [positions[3 * v] as f64, positions[3 * v + 1] as f64, positions[3 * v + 2] as f64];
        let mut d = vec![f64::INFINITY; prims.len()];
        let mut dmin = f64::INFINITY;
        let mut group = 0;
        for (i, q) in prims.iter().enumerate() {
            if !q.bounds.contains(p, reach) { continue; }
            d[i] = q.sdf(p);
            if d[i] < dmin { dmin = d[i]; if !q.subtract { group = q.group; } }
        }
        let share = |g: u32| -> f64 {
            if g == 0 { return 1.0; }
            joins.iter().find(|j| j.group == g).map_or(1.0, |j| j.share(p, j.k.max(4.0 * falloff)))
        };
        let mut acc: Vec<(String, f64)> = Vec::with_capacity(8);
        let (mut ts, mut tw) = (0.0, 0.0);
        for (i, q) in prims.iter().enumerate() {
            if d[i] == f64::INFINITY { continue; }
            let excess = d[i] - dmin;
            let t = (-excess / tone_falloff).exp();
            ts += t * q.tone.unwrap_or(CLAY_TONE);
            tw += t;
            let w = if q.group == group { (-excess / falloff).exp() } else {
                // Blend the falloff from the normal one (at the root) to the seam's.
                let s = share(group) * share(q.group);
                let inv = s / falloff + (1.0 - s) / seam.min(falloff).max(1e-9);
                (-excess * inv).exp()
            };
            if w < 1e-4 { continue; }
            match &q.owner {
                Owner::Bone(b) => accumulate(&mut acc, b, w),
                Owner::Weights(f) => for (name, pw) in f(p) { accumulate(&mut acc, &name, w * pw) },
                Owner::None => {}
            }
        }
        let mut idx = [0u16; 4];
        let mut wt = [0f32; 4];
        write_influences(&acc, bone_index, &mut idx, &mut wt)?;
        Ok((idx, wt, if tw > 0.0 { ts / tw } else { CLAY_TONE }))
    }).collect();
    let mut skin = Skin { index: Vec::with_capacity(n * 4), weight: Vec::with_capacity(n * 4), tones: Vec::with_capacity(n) };
    for r in per {
        let (i, w, t) = r?;
        skin.index.extend_from_slice(&i);
        skin.weight.extend_from_slice(&w);
        skin.tones.push(t);
    }
    Ok(skin)
}

/// One-ring adjacency in stable triangle order, without welding close vertices.
pub(crate) fn neighbours(n: usize, indices: &[u32]) -> Vec<Vec<usize>> {
    let mut nbr: Vec<Vec<usize>> = vec![vec![]; n];
    for t in indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (a, b) = (a as usize, b as usize);
            if !nbr[a].contains(&b) { nbr[a].push(b); }
            if !nbr[b].contains(&a) { nbr[b].push(a); }
        }
    }
    nbr
}
