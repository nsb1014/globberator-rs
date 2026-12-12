use crate::layout::{layout, Layout};
use crate::skin::{skin_clay, write_influences};
use crate::{TipContacts, CLAY_TONE};
use anyhow::{ensure, Context, Result};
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
    /// A draft has only joints and contact landmarks to frame.
    pub fn bounds(&self) -> (V3, V3) {
        if self.positions.is_empty() && self.report["draft"] == true {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for p in self.bones.iter().filter(|b| b.parent.is_some()).map(|b| b.rest)
                .chain(self.contacts.iter().map(|(_, p)| *p)) {
                for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
            }
            return (lo, hi);
        }
        bounds_of(&self.positions)
    }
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

/// The pivot, across the bone, about which a joint's skin keeps its volume
/// to first order when the joint bends or side-bends.
///
/// Turning the bones a joint moves by a small angle θ about axis u through c
/// displaces each skinned point by W·θ·u×(p−c), W the weight of those bones.
/// The volume changes by θ·u·∫(p−c)×∇W dV = θ·u·(M − c×F), with, by the
/// divergence theorem on the closed surface, M = ∮W·p×n dS and F = ∮W·n dS.
/// Requiring zero for the bend and side axes (both across the bone `a`)
/// gives two linear equations for c across the bone; along it c stays at
/// `head`. Returns None when the weights hold nothing to solve for.
pub fn volume_pivot(positions: &[f32], indices: &[u32], w: &[f64], head: V3, a: V3) -> Option<V3> {
    let at = |v: u32| { let v = 3 * v as usize; [positions[v] as f64, positions[v + 1] as f64, positions[v + 2] as f64] };
    let (mut m, mut f) = ([0.0; 3], [0.0; 3]);
    for t in indices.chunks_exact(3) {
        let wt = (w[t[0] as usize] + w[t[1] as usize] + w[t[2] as usize]) / 3.0;
        if wt <= 0.0 { continue; }
        let (p0, p1, p2) = (at(t[0]), at(t[1]), at(t[2]));
        let n2 = cross(sub(p1, p0), sub(p2, p0)); // 2·area·n
        let c = sub(scale(add(add(p0, p1), p2), 1.0 / 3.0), head);
        m = add(m, scale(cross(c, n2), 0.5 * wt));
        f = add(f, scale(n2, 0.5 * wt));
    }
    let a = norm(a);
    let reference = if dot(a, [0.0, 1.0, 0.0]).abs() < 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let e1 = norm(cross(a, reference));
    let e2 = cross(a, e1);
    // c = head + x·e1 + y·e2: (x·e1 + y·e2)·(F×u) = M·u for u = e1, e2.
    let (r1, r2) = (cross(f, e1), cross(f, e2));
    let (a11, a12, b1) = (dot(e1, r1), dot(e2, r1), dot(m, e1));
    let (a21, a22, b2) = (dot(e1, r2), dot(e2, r2), dot(m, e2));
    let det = a11 * a22 - a12 * a21;
    let scale_f = dot(f, f).sqrt();
    if det.abs() <= 1e-9 * scale_f * scale_f || scale_f <= 0.0 { return None; }
    let x = (b1 * a22 - a12 * b2) / det;
    let y = (a11 * b2 - a21 * b1) / det;
    Some(add(head, add(scale(e1, x), scale(e2, y))))
}

/// Centre each appendage's root pivot in the skin it bends.
///
/// Linear blend skinning changes a joint's volume in proportion to the bend
/// angle when the pivot sits off the centre of the skin its weights bend:
/// one side of the root swells and the other collapses (a shoulder set on
/// the chest wall bulges the chest when the leg swings). So, as a rigger
/// would, move the root bone's head across the bone (never along it) to the
/// pivot that keeps the volume to first order (`volume_pivot`). The clay and
/// the weights stay as built; only the point the appendage turns about
/// moves, and never by more than the root's own reach. `"pivot": "mount"` on
/// a limb or part keeps the authored joint. Returns what moved.
fn centre_pivots(recipe: &Recipe, lay: &Layout, bones: &mut [Bone], positions: &[f32], indices: &[u32], skin_index: &[u16], skin_weight: &[f32]) -> Vec<Value> {
    let keep: Vec<&str> = recipe.limbs().iter().chain(recipe.parts().iter())
        .filter(|x| json::s(x, "pivot") == Some("mount")).filter_map(|x| json::s(x, "uid")).collect();
    let n = positions.len() / 3;
    let mut out = vec![];
    for (join, name) in lay.joins.iter().zip(&lay.join_bones) {
        if keep.iter().any(|u| name == u || name.strip_prefix(u).is_some_and(|r| r.starts_with('_'))) { continue; }
        let Some(b) = bones.iter().position(|x| &x.name == name) else { continue };
        let mut moved = vec![false; bones.len()];
        for i in 0..bones.len() {
            let mut c = Some(i);
            while let Some(k) = c { if k == b { moved[i] = true; break; } c = bones[k].parent; }
        }
        let w: Vec<f64> = (0..n).map(|v| (0..4).filter(|&k| moved[skin_index[4 * v + k] as usize]).map(|k| skin_weight[4 * v + k] as f64).sum()).collect();
        let head = bones[b].rest;
        let Some(c) = volume_pivot(positions, indices, &w, head, join.axis) else { continue };
        let shift = sub(c, head);
        // The pivot may move only within the skin the joint bends: the
        // radius of its blend zone across the bone (and never past the root).
        let (mut sw, mut r2) = (0.0, 0.0);
        for v in 0..n {
            let z = 4.0 * w[v] * (1.0 - w[v]);
            if z <= 0.0 { continue; }
            let d = sub([positions[3 * v] as f64, positions[3 * v + 1] as f64, positions[3 * v + 2] as f64], head);
            let d = sub(d, scale(join.axis, dot(d, join.axis)));
            sw += z;
            r2 += z * dot(d, d);
        }
        let zone = if sw > 0.0 { (r2 / sw).sqrt() } else { 0.0 };
        let limit = zone.min(join.reach.max(join.k));
        if len(shift) > limit {
            out.push(serde_json::json!({"bone": name, "shift": 0.0, "kept": "the volume-keeping pivot lies outside the skin the joint bends", "wanted": round_dp(len(shift), 4), "limit": round_dp(limit, 4)}));
            continue;
        }
        bones[b].rest = c;
        out.push(serde_json::json!({"bone": name, "shift": round_dp(len(shift), 4), "from": head.map(|x| round_dp(x, 4)), "to": c.map(|x| round_dp(x, 4))}));
    }
    out
}

fn index_bones(lay: &Layout) -> HashMap<String, usize> {
    lay.bones.iter().enumerate().map(|(i, b)| (b.name.clone(), i)).collect()
}

/// Both paths use the same hierarchy, ground translation and override order.
/// Only assembled clay provides a surface for automatic pivot centering.
fn skeleton(
    recipe: &Recipe, lay: &Layout, bone_index: &HashMap<String, usize>, ground: f64,
    auto_pivots: impl FnOnce(&mut [Bone]) -> Vec<Value>,
) -> Result<(Vec<Bone>, Vec<Value>, Vec<(String, V3)>)> {
    let lift = |p: V3| [p[0], p[1] + ground, p[2]];

    let mut bones: Vec<Bone> = lay.bones.iter().map(|b| Bone {
        name: b.name.clone(), parent: b.parent.as_ref().map(|p| bone_index[p]),
        // The root is the ground origin.
        rest: if b.parent.is_none() { [0.0; 3] } else { lift(b.position) }, leaf: b.leaf,
    }).collect();
    let mut pivots = auto_pivots(&mut bones);
    // Bone heads are absolute rest coordinates. Changing a head preserves
    // all child positions and the mesh. Export derives fresh local transforms
    // and inverse binds from the adjusted bones.
    if let Some(overrides) = recipe.get("rig").get("pivots") {
        for (name, target) in overrides.as_object().context("rig.pivots must map exact bone names to [x,y,z]")? {
            let &b = bone_index.get(name).with_context(|| format!("rig.pivots: no bone {name}"))?;
            ensure!(bones[b].parent.is_some(), "rig.pivots: {name} is the ground origin");
            let p: V3 = serde_json::from_value(target.clone()).with_context(|| format!("rig.pivots.{name} requires [x,y,z]"))?;
            let to = lift(p);
            ensure!(to.iter().all(|x| (*x as f32).is_finite()), "rig.pivots.{name} exceeds the export range");
            let from = bones[b].rest;
            bones[b].rest = to;
            pivots.retain(|row| row["bone"] != name.as_str());
            pivots.push(json!({"bone": name, "source":"rig.pivots", "from":from, "to":to, "shift":len(sub(to,from))}));
        }
    }
    let contacts: Vec<(String, V3)> = lay.contacts.iter().map(|(k, p)| (k.clone(), lift(*p))).collect();
    Ok((bones, pivots, contacts))
}

/// Skeleton-only preview for motion studies. Layout still resolves generator
/// mounts and authored contacts. No field is sampled or skinned, so automatic
/// pivots and mesh-derived heel, toe and sole contacts require a full build.
/// Use this asset for joint sampling only, never export or mesh diagnostics.
pub fn draft(recipe: &Recipe) -> Result<Asset> {
    let lay = layout(recipe)?;
    let bone_index = index_bones(&lay);
    let (floor, source) = match lay.contacts.iter().map(|(_, p)| p[1]).reduce(f64::min) {
        Some(y) => (y, "contacts"),
        None => (lay.bones.iter().filter(|b| b.parent.is_some())
            .map(|b| b.position[1]).reduce(f64::min).unwrap_or(0.0), "bones"),
    };
    let ground = -floor;
    let (bones, pivots, contacts) = skeleton(recipe, &lay, &bone_index, ground, |_| vec![])?;
    let report = json!({
        "draft": true, "name": recipe.name(), "bones": bones.len(), "pivots": pivots,
        "vertices": 0, "triangles": 0, "groundShift": ground, "groundSource": source,
        "note": "Skeleton preview. Ground uses the lowest authored contact or the lowest layout joint. Automatic pivot centering and mesh-derived foot contacts require a full build."
    });
    Ok(Asset {
        name: recipe.name().to_string(), positions: vec![], normals: vec![], colors: vec![],
        indices: vec![], skin_index: vec![], skin_weight: vec![], bones, bone_index, contacts,
        layout: lay, report, ground,
    })
}

pub fn assemble(recipe: &Recipe, opts: &AssembleOptions) -> Result<Asset> {
    let t0 = std::time::Instant::now();
    let clay = recipe.get("clay");
    let voxel = opts.voxel.unwrap_or_else(|| json::f(clay, "voxel", 0.008));
    let smoothing = opts.smoothing.unwrap_or_else(|| json::f(clay, "smoothing", 3.0) as usize);
    let falloff = opts.falloff.unwrap_or_else(|| json::f(clay, "weightFalloff", 0.012));

    let lay = layout(recipe)?;
    let bone_index = index_bones(&lay);
    // Separate fields guarantee independent vertices and influences even
    // where the surfaces overlap. Preserve primitive order within each field.
    let joins: Vec<gb_clay::Join> = lay.joins.iter().map(|j| gb_clay::Join { floor: 2.0 * voxel, ..j.clone() }).collect();
    let diffusion = recipe.get("skin").get("diffusion")
        .map(|v| crate::diffusion::Diffusion::parse(v, &bone_index)).transpose()?;
    let mut fields = vec![vec![]; lay.independent.len() + 1];
    for (&id, prim) in lay.shells.iter().zip(&lay.primitives) {
        fields[id].push(prim.clone());
    }
    let (mut positions, mut indices) = (vec![], vec![]);
    let (mut skin_index, mut skin_weight, mut tones) = (vec![], vec![], vec![]);
    let mut field_time = t0.elapsed();
    let mut mesh_time = std::time::Duration::ZERO;
    let mut dims = [0; 3];
    let mut shells = vec![];
    for (id, field) in fields.iter().enumerate() {
        let prims = if lay.independent.is_empty() { &lay.primitives } else { field };
        if id == 0 && prims.is_empty() && !lay.independent.is_empty() { continue; }
        let start = std::time::Instant::now();
        let mut grid = Grid::new(primitive_bounds(prims, voxel), voxel)?;
        grid.sample(prims, &joins)?;
        field_time += start.elapsed();
        let start = std::time::Instant::now();
        let mesh = mesh_field(&grid, smoothing);
        mesh_time += start.elapsed();
        if id == 0 {
            dims = grid.dims;
        } else {
            let name = &lay.independent[id - 1];
            if mesh.indices.is_empty() { anyhow::bail!("independent surface {name} has no triangles, check its shapes or decrease the voxel size"); }
            shells.push(json!({"name": name, "grid": grid.dims, "vertices": mesh.positions.len()/3, "triangles": mesh.indices.len()/3}));
        }
        let mut skin = skin_clay(&mesh.positions, prims, &joins, &bone_index, falloff, voxel, voxel * 0.2)?;
        if let Some(d) = &diffusion {
            d.apply(&mesh.positions, &mesh.indices, prims, &bone_index, &mut skin)?;
        }
        let offset = (positions.len() / 3) as u32;
        positions.extend(mesh.positions);
        indices.extend(mesh.indices.into_iter().map(|i| i + offset));
        skin_index.extend(skin.index);
        skin_weight.extend(skin.weight);
        tones.extend(skin.tones);
    }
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
    // Painted weights: the recipe's `skin.paint` strokes, in order.
    let painted = crate::paint::paint(recipe.get("skin"), &lay.bones, &bone_index, &positions, &indices, &mut skin_index, &mut skin_weight)?;
    let colors: Vec<f32> = tones.iter().flat_map(|&t| { let c = srgb_to_linear(t) as f32; [c, c, c] }).collect();

    let mut min_y = f32::INFINITY;
    for v in positions.chunks_exact(3) { min_y = min_y.min(v[1]); }
    let ground = -(min_y as f64);
    for v in positions.chunks_exact_mut(3) { v[1] = (v[1] as f64 + ground) as f32; }
    let (bones, pivots, mut contacts) = skeleton(recipe, &lay, &bone_index, ground, |bones| {
        centre_pivots(recipe, &lay, bones, &positions, &indices, &skin_index, &skin_weight)
    })?;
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
    let mut report = json!({
        "name": recipe.name(),
        "voxel": voxel,
        "paint": painted,
        "thinFeatures": thin_features(&lay.primitives, voxel),
        "pivots": pivots,
        "partFits": lay.fits,
        "grid": dims,
        "independentSurfaces": shells,
        "vertices": positions.len() / 3,
        "triangles": indices.len() / 3,
        "primitives": lay.primitives.len(),
        "bones": bones.len(),
        "groundShift": ground,
        "bounds": {"min": lo, "max": hi},
        "timings": {"field": field_time.as_millis() as u64, "mesh": mesh_time.as_millis() as u64, "total": t0.elapsed().as_millis() as u64},
    });
    if diffusion.is_some() { report["diffusion"] = recipe.get("skin")["diffusion"].clone(); }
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
        "fix": format!("if a reference-matched GLB close-up shows it stair-stepped or broken: thicken to >= {:.4} where the reference allows, or compare a finer export (--voxel {:.4}); --texture 2048 keeps baked detail", 2.5 * voxel, 0.8 * r)
    })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_uses_layout_contacts_and_explicit_pivots_without_a_field() {
        let mut recipe = Recipe(json!({
            "format": "globberator3js.recipe",
            "spine": [{"id":"a","z":-1,"y":2},{"id":"b","z":0,"y":2},{"id":"c","z":1,"y":2}],
            "rig": {"pivots":{"chest":[0.0,2.25,0.1]}},
            "limbs": [{"uid":"leg","role":"leg","mirror":false,"mount":{"bind":["a","b",1]},
                "segments":[[0,-1,0]], "radii":[0.1,0.1], "tip":{"part":"hoof"}}],
            "clay": {"voxel": 0}
        }));
        let a = draft(&recipe).unwrap();
        assert_eq!(a.vertex_count(), 0);
        assert!(a.indices.is_empty() && a.skin_weight.is_empty());
        assert_eq!(a.report["groundSource"], "contacts");
        assert_eq!(a.contacts.iter().map(|(_, p)| p[1]).reduce(f64::min), Some(0.0));
        assert_eq!(a.bone("root").unwrap().rest, [0.0; 3]);
        assert_eq!(a.bone("chest").unwrap().rest, [0.0, 2.25 + a.ground, 0.1]);
        assert_eq!(a.bone("leg_end").unwrap().parent, Some(a.bone_index["leg_0"]));
        assert_eq!(a.bounds().0[1], 0.0);
        recipe.0["limbs"][0]["tip"] = Value::Null;
        let b = draft(&recipe).unwrap();
        assert_eq!(b.report["groundSource"], "bones");
        assert_eq!(b.ground, -1.0);
        recipe.0["rig"]["pivots"]["root"] = json!([0,0,0]);
        assert!(draft(&recipe).is_err());
    }
}
