//! Pendant (drop) ear: a thin folded flap built as a ring mesh (thinner than a
//! voxel). Levels are `[y, frontX, rearX, distanceFromMidline, thickness]` in
//! the host head's trace space. Root bone at `pivot`, tip bone mid-blade.
use crate::head::TraceFrame;
use crate::{BoneSpec, DirectMesh, PartOut};
use gb_core::{json, linspace, math::*, Pchip};
use serde_json::Value;
use std::f64::consts::PI;

const SIDES: usize = 48;

pub struct Host<'a> { pub origin: V3, pub size: f64, pub pitch: f64, pub bone: &'a str }

pub fn drop_ear(uid: &str, side: f64, suffix: &str, host: &Host, clearance: Option<&dyn Fn(V3) -> f64>, params: &Value) -> PartOut {
    let frame = TraceFrame::new(params, host.origin, host.size, host.pitch);
    let levels = json::rows(params.get("levels").unwrap_or(&Value::Null));
    let xs: Vec<f64> = levels.iter().map(|l| l[0]).collect();
    let cols: Vec<Vec<f64>> = levels.iter().map(|l| l[1..].to_vec()).collect();
    let profile = Pchip::new(&xs, &cols);
    let y0 = levels[0][0];
    let y1 = levels.last().unwrap()[0];
    let span = y1 - y0;
    let mut ys = linspace(y0, y1, 49);
    ys.extend(json::nums(params.get("extraLevels").unwrap_or(&Value::Null)));
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.dedup();
    let fold_scale = json::f(params, "foldScale", 1.0);
    let curl = json::f(params, "trailingCurl", 1.0);
    let billow_scale = json::f(params, "billowScale", 1.0);

    let mut positions: Vec<f64> = Vec::new();
    let mut hang: Vec<f64> = Vec::new();
    let mut tmp = [0.0; 4];
    for &y in &ys {
        profile.eval_into(y, &mut tmp);
        let [front, rear, width, thick] = tmp;
        for i in 0..SIDES {
            let a = (i as f64 * 2.0 * PI) / SIDES as f64;
            let t = 0.5 + 0.5 * a.cos();
            let fold = fold_scale * (6.4 * (-((t - 0.2) / 0.22).powi(2)).exp() - 6.0 * (-((t - 0.79) / 0.16).powi(2)).exp())
                * ((PI * (y - (y0 - 1.0))) / (span + 21.0)).sin();
            let x = front + (rear - front) * t;
            let flare = (PI * ((y - y0) / (span * 1.055)).min(1.0)).sin().powf(0.55);
            let inset = (7.0 + 5.0 * t) * ((y - (y0 + 39.0)) / (span * 0.71)).max(0.0).powf(1.15);
            let turn = curl * (8.0 * t + 9.0 * t * t) * ((rear - front) / 38.0).min(1.0);
            let billow = billow_scale * 6.0 * (PI * ((y - (y0 + 22.0)) / (span * 0.84)).max(0.0).min(1.0)).sin().powf(1.6) * (1.0 - t).powf(1.5);
            let w = width + fold + thick * a.sin() - inset - turn * flare + billow;
            let p = frame.to_world(x, y, side * w);
            positions.extend_from_slice(&p);
            hang.push((y - y0) / span);
        }
    }
    let rings = ys.len();
    let mut indices: Vec<u32> = Vec::new();
    for j in 0..rings - 1 {
        for i in 0..SIDES {
            let a = (j * SIDES + i) as u32;
            let b = (j * SIDES + (i + 1) % SIDES) as u32;
            let s = SIDES as u32;
            indices.extend_from_slice(&[a, b, b + s, a, b + s, a + s]);
        }
    }
    for (ring, flip) in [(0usize, true), (rings - 1, false)] {
        let c = (positions.len() / 3) as u32;
        let mut cc = [0.0; 3];
        for i in 0..SIDES { for k in 0..3 { cc[k] += positions[3 * (ring * SIDES + i) + k]; } }
        positions.extend_from_slice(&[cc[0] / SIDES as f64, cc[1] / SIDES as f64, cc[2] / SIDES as f64]);
        hang.push(if ring == 0 { 0.0 } else { 1.0 });
        for i in 0..SIDES {
            let a = (ring * SIDES + i) as u32;
            let b = (ring * SIDES + (i + 1) % SIDES) as u32;
            if flip { indices.extend_from_slice(&[c, b, a]) } else { indices.extend_from_slice(&[c, a, b]) }
        }
    }
    let mut vol = 0.0;
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (3 * t[0] as usize, 3 * t[1] as usize, 3 * t[2] as usize);
        let p = &positions;
        vol += p[a] * (p[b + 1] * p[c + 2] - p[b + 2] * p[c + 1]) - p[a + 1] * (p[b] * p[c + 2] - p[b + 2] * p[c]) + p[a + 2] * (p[b] * p[c + 1] - p[b + 1] * p[c]);
    }
    if vol < 0.0 { for t in indices.chunks_exact_mut(3) { t.swap(1, 2); } }

    let pv = json::nums(params.get("pivot").unwrap_or(&Value::Null));
    let pivot = frame.to_world(pv[0], pv[1], side * pv[2]);
    let rest = json::obj(params, "rest");
    let splay = json::f(&rest, "splay", 0.0) * PI / 180.0 * side;
    let swing = json::f(&rest, "swing", 0.0) * PI / 180.0;
    if splay != 0.0 || swing != 0.0 {
        let (cs, ss, cw, sw) = (splay.cos(), splay.sin(), swing.cos(), swing.sin());
        for k in (0..positions.len()).step_by(3) {
            let (mut x, mut y, mut z) = (positions[k] - pivot[0], positions[k + 1] - pivot[1], positions[k + 2] - pivot[2]);
            (x, y) = (x * cs - y * ss, x * ss + y * cs);
            (y, z) = (y * cw - z * sw, y * sw + z * cw);
            positions[k] = x + pivot[0];
            positions[k + 1] = y + pivot[1];
            positions[k + 2] = z + pivot[2];
        }
    }
    if let Some(dist) = clearance {
        if params.get("clearance") != Some(&Value::Bool(false)) {
            conform(&mut positions, rings, &hang, side, dist, json::f(params, "clearance", 0.006));
        }
    }
    let root = format!("{uid}{suffix}");
    let tip = format!("{uid}_tip{suffix}");
    let tip_ring = (0.55 * (rings - 1) as f64).round() as usize;
    let mut tc = [0.0; 3];
    for i in 0..SIDES { for k in 0..3 { tc[k] += positions[3 * (tip_ring * SIDES + i) + k]; } }
    let bones = vec![
        BoneSpec::new(&root, Some(host.bone), pivot),
        BoneSpec::new(&tip, Some(&root), [tc[0] / SIDES as f64, tc[1] / SIDES as f64, tc[2] / SIDES as f64]),
    ];
    let weights = hang.iter().map(|&h| {
        let to_ear = smoothstep(0.08, 0.3, h);
        let to_tip = smoothstep(0.45, 0.75, h);
        vec![(host.bone.to_string(), 1.0 - to_ear), (root.clone(), to_ear * (1.0 - to_tip)), (tip.clone(), to_ear * to_tip)]
    }).collect();
    PartOut {
        meshes: vec![DirectMesh { positions: positions.iter().map(|&v| v as f32).collect(), indices, weights, tone: json::fo(params, "tone") }],
        bones,
        ..Default::default()
    }
}

/// Shift each ring outward until every vertex clears the surface by `gap`;
/// smoothed down the blade, eased in from the root.
fn conform(positions: &mut [f64], rings: usize, hang: &[f64], side: f64, distance: &dyn Fn(V3) -> f64, gap: f64) {
    let mut need = vec![0.0; rings];
    for _ in 0..3 {
        for j in 0..rings {
            if hang[j * SIDES] < 0.12 { continue; }
            let mut worst = 0f64;
            for i in 0..SIDES {
                let k = 3 * (j * SIDES + i);
                let d = distance([positions[k] + side * need[j], positions[k + 1], positions[k + 2]]);
                worst = worst.max(gap - d);
            }
            need[j] += worst;
        }
    }
    let sigma = 3.0;
    let mut out = vec![0.0; rings];
    for j in 0..rings {
        let (mut sum, mut ws) = (0.0, 0.0);
        for k in 0..rings {
            let w = (-(((k as f64 - j as f64) / sigma).powi(2)) / 2.0).exp();
            sum += w * need[k];
            ws += w;
        }
        out[j] = need[j].max(sum / ws);
    }
    for _ in 0..2 {
        for j in 1..rings - 1 { out[j] = need[j].max((out[j - 1] + 2.0 * out[j] + out[j + 1]) / 4.0); }
    }
    for j in 0..rings {
        let h = hang[j * SIDES];
        let ease = clamp((h - 0.02) / 0.15, 0.0, 1.0);
        let dx = side * out[j] * if h < 0.12 { ease } else { 1.0 };
        for i in 0..SIDES { positions[3 * (j * SIDES + i)] += dx; }
    }
    positions[3 * (rings * SIDES + 1)] += side * out[rings - 1];
}
