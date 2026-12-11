use crate::layout::{layout, Layout};
use crate::skin::{skin_clay, write_influences};
use crate::{TipContacts, CLAY_TONE};
use anyhow::Result;
use gb_clay::{mesh_field, primitive_bounds, Grid};
use gb_core::{json, math::*, Recipe};
use serde_json::{json, Value};
use std::collections::HashMap;

/// A bone at rest. Bones carry no rest rotation: frames are world-aligned.
#[derive(Clone, Debug)]
pub struct Bone { pub name: String, pub parent: Option<usize>, pub rest: V3, pub leaf: bool }

pub struct Asset {
    pub name: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub skin_index: Vec<u16>,
    pub skin_weight: Vec<f32>,
    pub bones: Vec<Bone>,
    pub bone_index: HashMap<String, usize>,
    pub contacts: Vec<(String, V3)>,
    pub layout: Layout,
    pub report: Value,
    pub ground: f64,
}

impl Asset {
    pub fn bone(&self, name: &str) -> Option<&Bone> { self.bone_index.get(name).map(|&i| &self.bones[i]) }
    pub fn vertex_count(&self) -> usize { self.positions.len() / 3 }
    pub fn bounds(&self) -> (V3, V3) { bounds_of(&self.positions) }
}

pub fn bounds_of(p: &[f32]) -> (V3, V3) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in p.chunks_exact(3) { for k in 0..3 { lo[k] = lo[k].min(v[k] as f64); hi[k] = hi[k].max(v[k] as f64); } }
    (lo, hi)
}

pub fn srgb_to_linear(c: f64) -> f64 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }

/// Area-weighted vertex normals (three.js computeVertexNormals).
pub fn vertex_normals(positions: &[f32], indices: &[u32]) -> Vec<f32> {
    let mut acc = vec![0f64; positions.len()];
    let p = |i: u32| { let i = 3 * i as usize; [positions[i] as f64, positions[i + 1] as f64, positions[i + 2] as f64] };
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let n = cross(sub(c, b), sub(a, b));
        for &i in t { for k in 0..3 { acc[3 * i as usize + k] += n[k]; } }
    }
    acc.chunks_exact(3).flat_map(|n| { let u = norm([n[0], n[1], n[2]]); [u[0] as f32, u[1] as f32, u[2] as f32] }).collect()
}

#[derive(Clone, Debug, Default)]
pub struct AssembleOptions { pub voxel: Option<f64>, pub smoothing: Option<usize>, pub falloff: Option<f64> }

/// Joint indices in the placed catalog tip's subtree, in skin order.
/// The arm/leg terminal is deliberately not part of the tip subtree.
pub fn tip_bones(limb: &crate::LimbEntry, bones: &[Bone], index: &HashMap<String, usize>) -> Vec<usize> {
    let Some(root) = limb.tip_bone.as_ref().and_then(|n| index.get(n)).copied() else { return vec![] };
    let mut indices = vec![root];
    for (i, bone) in bones.iter().enumerate().skip(root + 1) {
        if bone.parent.is_some_and(|p| indices.contains(&p)) { indices.push(i); }
    }
    indices
}

pub fn assemble(recipe: &Recipe, opts: &AssembleOptions) -> Result<Asset> {
    let t0 = std::time::Instant::now();
    let clay = recipe.get("clay");
    let voxel = opts.voxel.unwrap_or_else(|| json::f(clay, "voxel", 0.008));
    let smoothing = opts.smoothing.unwrap_or_else(|| json::f(clay, "smoothing", 3.0) as usize);
    let falloff = opts.falloff.unwrap_or_else(|| json::f(clay, "weightFalloff", 0.012));

    let lay = layout(recipe)?;
    let bone_index: HashMap<String, usize> = lay.bones.iter().enumerate().map(|(i, b)| (b.name.clone(), i)).collect();
    let mut grid = Grid::new(primitive_bounds(&lay.primitives, voxel), voxel)?;
    // Past an appendage's root its seam keeps a fillet of two voxels.
    let joins: Vec<gb_clay::Join> = lay.joins.iter().map(|j| gb_clay::Join { floor: 2.0 * voxel, ..j.clone() }).collect();
    grid.sample(&lay.primitives, &joins)?;
    let t1 = t0.elapsed();
    let clay_mesh = mesh_field(&grid, smoothing);
    let t2 = t0.elapsed();
    let skin = skin_clay(&clay_mesh.positions, &lay.primitives, &joins, &bone_index, falloff, voxel, voxel * 0.2)?;

    let mut positions = clay_mesh.positions;
    let mut indices = clay_mesh.indices;
    let mut skin_index = skin.index;
    let mut skin_weight = skin.weight;
    let mut tones = skin.tones;
    for m in &lay.meshes {
        let vo = (positions.len() / 3) as u32;
        let n = m.positions.len() / 3;
        positions.extend_from_slice(&m.positions);
        for v in 0..n {
            let mut acc: Vec<(String, f64)> = vec![];
            for (name, w) in &m.weights[v] {
                if let Some(e) = acc.iter_mut().find(|(k, _)| k == name) { e.1 += w } else { acc.push((name.clone(), *w)) }
            }
            let (mut i4, mut w4) = ([0u16; 4], [0f32; 4]);
            write_influences(&acc, &bone_index, &mut i4, &mut w4)?;
            skin_index.extend_from_slice(&i4);
            skin_weight.extend_from_slice(&w4);
            tones.push(m.tone.unwrap_or(CLAY_TONE));
        }
        indices.extend(m.indices.iter().map(|i| i + vo));
    }
    let colors: Vec<f32> = tones.iter().flat_map(|&t| { let c = srgb_to_linear(t) as f32; [c, c, c] }).collect();

    let mut min_y = f32::INFINITY;
    for v in positions.chunks_exact(3) { min_y = min_y.min(v[1]); }
    let ground = -(min_y as f64);
    for v in positions.chunks_exact_mut(3) { v[1] = (v[1] as f64 + ground) as f32; }
    let lift = |p: V3| [p[0], p[1] + ground, p[2]];

    let bones: Vec<Bone> = lay.bones.iter().map(|b| Bone {
        name: b.name.clone(), parent: b.parent.as_ref().map(|p| bone_index[p]),
        // The root is the ground origin.
        rest: if b.parent.is_none() { [0.0; 3] } else { lift(b.position) }, leaf: b.leaf,
    }).collect();
    let mut contacts: Vec<(String, V3)> = lay.contacts.iter().map(|(k, p)| (k.clone(), lift(*p))).collect();
    {
        // Feet as built: heel, sole and toe from the vertices the foot bone carries
        // (the Python underside_contacts), so the motion plants the real sole.
        for (key, limb) in &lay.limbs {
            if !limb.role.to_ascii_lowercase().contains("leg") || limb.tip_contacts == TipContacts::Anatomical { continue; }
            let sampled_bones = if limb.tip_contacts == TipContacts::TipMesh {
                tip_bones(limb, &bones, &bone_index)
            } else {
                let Some(&terminal) = limb.bones.last().and_then(|b| bone_index.get(b)) else { continue };
                vec![terminal]
            };
            let pts: Vec<V3> = (0..positions.len() / 3).filter(|&v| {
                let (mut best, mut w) = (usize::MAX, 0f32);
                for k in 0..4 { if skin_weight[4 * v + k] > w { w = skin_weight[4 * v + k]; best = skin_index[4 * v + k] as usize; } }
                sampled_bones.contains(&best) && w > 0.5
            }).map(|v| [positions[3 * v] as f64, positions[3 * v + 1] as f64, positions[3 * v + 2] as f64]).collect();
            if pts.len() < 3 {
                if limb.tip_contacts == TipContacts::TipMesh {
                    anyhow::bail!("limb {key}: tip.contactMode tipMesh needs at least 3 vertices dominated by the tip subtree; check tip exposure or use a finer voxel");
                }
                continue;
            }
            let low = pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            let high = pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
            let band: Vec<&V3> = pts.iter().filter(|p| p[1] <= low + 0.15 * (high - low)).collect();
            let nb = band.len() as f64;
            let sole = [band.iter().map(|p| p[0]).sum::<f64>() / nb, low, band.iter().map(|p| p[2]).sum::<f64>() / nb];
            let heel = **band.iter().min_by(|a, b| a[2].partial_cmp(&b[2]).unwrap()).unwrap();
            let toe = **band.iter().max_by(|a, b| a[2].partial_cmp(&b[2]).unwrap()).unwrap();
            for (name, p) in [("heel", heel), ("sole", sole), ("toe", toe)] {
                let k = format!("{key}.{name}");
                match contacts.iter_mut().find(|c| c.0 == k) { Some(c) => c.1 = p, None => contacts.push((k, p)) }
            }
        }
    }
    let normals = vertex_normals(&positions, &indices);
    let (lo, hi) = bounds_of(&positions);
    let report = json!({
        "name": recipe.name(),
        "voxel": voxel,
        "thinFeatures": thin_features(&lay.primitives, voxel),
        "partFits": lay.fits,
        "grid": grid.dims,
        "vertices": positions.len() / 3,
        "triangles": indices.len() / 3,
        "primitives": lay.primitives.len(),
        "bones": bones.len(),
        "groundShift": ground,
        "bounds": {"min": lo, "max": hi},
        "timings": {"field": t1.as_millis() as u64, "mesh": (t2 - t1).as_millis() as u64, "total": t0.elapsed().as_millis() as u64},
    });
    Ok(Asset {
        name: recipe.name().to_string(), positions, normals, colors, indices, skin_index, skin_weight,
        bones, bone_index, contacts, layout: lay, report, ground,
    })
}

/// Primitives whose thickest cross-section spans fewer than ~2.5 voxels come
/// out stair-stepped or broken. Listed by tag with the voxel that would hold them.
pub fn thin_features(prims: &[gb_clay::Prim], voxel: f64) -> Value {
    use gb_clay::Shape;
    let mut worst: std::collections::BTreeMap<String, f64> = Default::default();
    for p in prims {
        if p.subtract { continue; }
        let r = match &p.shape {
            Shape::RoundCone { r1, r2, .. } => r1.max(*r2),
            Shape::Ellipsoid { radii, .. } => radii[0].min(radii[1]).min(radii[2]),
            Shape::Loft { rings } => rings.iter().map(|g| g.ra.min(g.rb)).fold(0.0, f64::max),
            _ => continue,
        };
        let e = worst.entry(p.tag.clone()).or_insert(f64::INFINITY);
        *e = e.min(r);
    }
    Value::Array(worst.into_iter().filter(|(_, r)| 2.0 * r < 2.5 * voxel).map(|(tag, r)| json!({
        "tag": tag, "thickness": (2.0 * r * 1e4).round() / 1e4, "voxel": voxel,
        "fix": format!("thicken to >= {:.4} or build with voxel <= {:.4}", 2.5 * voxel, 0.8 * r)
    })).collect())
}
