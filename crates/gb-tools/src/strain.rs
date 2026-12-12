//! Local distortion of actual animation keys, independent of clipping and
//! joint sweeps. Keep one patch per kind per clip so a single crease crossing
//! many bones or persisting for an entire stride doesn't flood the report.
use gb_core::math::*;
use gb_motion::{pose_at, skin_vertices, Clip};
use gb_rig::Asset;
use serde_json::{json, Value};
use std::collections::HashMap;

const MIN_FACES: usize = 4;
const MIN_SHARE: f64 = 0.00005;
const COMPRESSION: f64 = 0.5;
const STRETCH: f64 = 1.7;
const WARN_COMPRESSION: f64 = 0.3;
const WARN_STRETCH: f64 = 2.5;

#[derive(Clone, Copy)]
enum Kind {
    Compression,
    Stretch,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Compression => "compression",
            Self::Stretch => "stretch",
        }
    }
    fn warning(self, ratio: f64) -> bool {
        match self {
            Self::Compression => ratio <= WARN_COMPRESSION,
            Self::Stretch => ratio >= WARN_STRETCH,
        }
    }
}

pub(crate) struct Finding {
    pub flag: Value,
    // Dense triangle indices, consumed directly by inspect, never serialized.
    pub faces: Vec<usize>,
}

fn point(pos: &[f32], v: u32) -> V3 {
    let i = 3 * v as usize;
    [pos[i] as f64, pos[i + 1] as f64, pos[i + 2] as f64]
}

fn triangle(idx: &[u32], face: usize) -> [u32; 3] {
    [idx[3 * face], idx[3 * face + 1], idx[3 * face + 2]]
}

// Inverse of the Gram matrix of the two edge vectors at rest, plus the
// reciprocal squared parallelogram area. This makes each key a linear scan.
struct Rest {
    face: usize,
    inv: [f64; 3],
    det_inv: f64,
    area: f64,
}

fn rest_faces(pos: &[f32], idx: &[u32]) -> Vec<Rest> {
    (0..idx.len() / 3)
        .filter_map(|face| {
            let [a, b, c] = triangle(idx, face).map(|v| point(pos, v));
            let (u, v) = (sub(b, a), sub(c, a));
            let det = len(cross(u, v));
            let (uu, vv) = (dot(u, u), dot(v, v));
            let w = sub(b, c);
            // Very thin rest slivers amplify tiny skinning/rounding errors.
            if det <= 0.015 * uu.max(vv).max(dot(w, w)) {
                return None;
            }
            let det_inv = 1. / (det * det);
            Some(Rest {
                face,
                inv: [vv * det_inv, -2. * dot(u, v) * det_inv, uu * det_inv],
                det_inv,
                area: det * 0.5,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Hit {
    face: usize,
    ratio: f64,
    area: f64,
}

fn hits(rest: &[Rest], pos: &[f32], idx: &[u32]) -> [Vec<Hit>; 2] {
    let mut found = [vec![], vec![]];
    for r in rest {
        let [a, b, c] = triangle(idx, r.face).map(|v| point(pos, v));
        let (u, v) = (sub(b, a), sub(c, a));
        // Eigenvalues of G_rest^-1 G_posed are squared principal stretches.
        // Their product equals the squared posed/rest area ratio.
        let n = cross(u, v);
        let det = dot(n, n) * r.det_inv;
        let trace = r.inv[0] * dot(u, u) + r.inv[1] * dot(u, v) + r.inv[2] * dot(v, v);
        let hit = |ratio| Hit {
            face: r.face,
            area: r.area,
            ratio,
        };
        if det < COMPRESSION * COMPRESSION {
            found[0].push(hit(det.sqrt()));
        }
        if trace > STRETCH * STRETCH {
            let largest = 0.5 * (trace + (trace * trace - 4. * det).max(0.).sqrt());
            if largest > STRETCH * STRETCH {
                found[1].push(hit(largest.sqrt()));
            }
        }
    }
    found
}

struct Peak {
    warning: bool,
    score: f64,
    ratio: f64,
    share: f64,
    frame: usize,
    anchor: u32,
    at: V3,
    faces: Vec<usize>,
}

fn edges([a, b, c]: [u32; 3]) -> [(u32, u32); 3] {
    [(a, b), (b, c), (c, a)].map(|(i, j)| (i.min(j), i.max(j)))
}

fn observe(
    best: &mut Option<Peak>,
    kind: Kind,
    frame: usize,
    hits: &[Hit],
    total: f64,
    pos: &[f32],
    idx: &[u32],
) {
    if hits.len() < MIN_FACES {
        return;
    }
    // Flood only the sparse set of affected faces. Vertex-only contacts and
    // disconnected components may not pool their area to qualify.
    let mut by_edge = HashMap::new();
    let mut adjacent = vec![vec![]; hits.len()];
    for (i, h) in hits.iter().enumerate() {
        for edge in edges(triangle(idx, h.face)) {
            if let Some(j) = by_edge.insert(edge, i) {
                adjacent[i].push(j);
                adjacent[j].push(i);
            }
        }
    }
    let mut seen = vec![false; hits.len()];
    let mut stack = Vec::new();
    let mut patch = Vec::new();
    for start in 0..hits.len() {
        if seen[start] {
            continue;
        }
        stack.push(start);
        patch.clear();
        let mut area = 0.;
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            patch.push(hits[i]);
            area += hits[i].area;
            stack.extend(adjacent[i].iter().copied());
        }
        let share = area / total;
        if patch.len() < MIN_FACES || share < MIN_SHARE {
            continue;
        }
        // An area-weighted median resists outliers and local over-tessellation.
        patch.sort_unstable_by(|a, b| a.ratio.total_cmp(&b.ratio).then(a.face.cmp(&b.face)));
        let mut mass = 0.;
        let mut ratio = patch[0].ratio;
        for h in &patch {
            mass += h.area;
            ratio = h.ratio;
            if mass >= area / 2. {
                break;
            }
        }
        let warning = kind.warning(ratio);
        let score = (1. - ratio).abs() * share.sqrt();
        if best
            .as_ref()
            .is_some_and(|b| (b.warning, b.score) >= (warning, score))
        {
            continue;
        }
        // Mark a real vertex near the patch centroid, even on a curved limb.
        let mut sum = [0.; 3];
        for h in &patch {
            for v in triangle(idx, h.face) {
                sum = add(sum, scale(point(pos, v), h.area));
            }
        }
        let center = scale(sum, 1. / (3. * area));
        let anchor = patch
            .iter()
            .flat_map(|h| triangle(idx, h.face))
            .min_by(|&a, &b| {
                len(sub(point(pos, a), center)).total_cmp(&len(sub(point(pos, b), center)))
            })
            .unwrap();
        *best = Some(Peak {
            warning,
            score,
            ratio,
            share,
            frame,
            anchor,
            at: point(pos, anchor),
            faces: patch.iter().map(|h| h.face).collect(),
        });
    }
}

pub(crate) fn find(asset: &Asset, clips: &[Clip]) -> Vec<Finding> {
    let mut out = vec![];
    if clips.is_empty() {
        return out;
    }
    let rest = rest_faces(&asset.positions, &asset.indices);
    let total = rest.iter().map(|f| f.area).sum();
    let owner = crate::diag::dominant_bone(asset);
    let kinds = [Kind::Compression, Kind::Stretch];
    for clip in clips {
        let mut best = [None, None];
        for (frame, &time) in clip.times.iter().enumerate() {
            let (q, p) = pose_at(asset, Some(clip), time as f64);
            let (positions, _) = skin_vertices(asset, &q, &p);
            let affected = hits(&rest, &positions, &asset.indices);
            for i in 0..2 {
                observe(
                    &mut best[i],
                    kinds[i],
                    frame,
                    &affected[i],
                    total,
                    &positions,
                    &asset.indices,
                );
            }
        }
        for (kind, peak) in kinds.into_iter().zip(best) {
            let Some(p) = peak else {
                continue;
            };
            let t = clip.times[p.frame] as f64;
            let bone = &asset.bones[owner[p.anchor as usize]].name;
            let metric = match kind {
                Kind::Compression => "areaRatio",
                Kind::Stretch => "stretchRatio",
            };
            let mut flag = json!({
                "source":"deformation","kind":kind.name(),"severity":if p.warning {"warning"} else {"info"},
                "clip":clip.name,"bone":bone,"frame":p.frame,"peakTime":t,"from":t,"to":t,
                "anchorVertex":p.anchor,"at":p.at,"restAt":point(&asset.positions,p.anchor),
                "triangles":p.faces.len(),"restAreaShare":p.share,
                "look":format!("{} at {t:.4}s: {bone} {}, {metric} {:.3} over {} triangles",clip.name,kind.name(),p.ratio,p.faces.len())
            });
            flag[metric] = json!(p.ratio);
            out.push(Finding {
                flag,
                faces: p.faces,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gb_motion::{Channel, Track};

    #[test]
    fn principal_stretch_catches_area_preserving_distortion_but_ignores_rigid_motion() {
        let idx = [0, 1, 2];
        let rest = rest_faces(&[0., 0., 0., 1., 0., 0., 1., 1., 0.], &idx);
        let rigid = [3., 2., 0., 3., 2., 1., 3., 3., 1.];
        assert!(hits(&rest, &rigid, &idx).iter().all(Vec::is_empty));
        let posed = [0., 0., 0., 2., 0., 0., 2., 0.5, 0.];
        let [compressed, stretched] = hits(&rest, &posed, &idx);
        assert!(compressed.is_empty());
        assert!((stretched[0].ratio - 2.).abs() < 1e-6);
    }

    #[test]
    fn isolated_or_tiny_patches_are_ignored() {
        let mut best = None;
        let hits: Vec<_> = (0..4)
            .map(|face| Hit {
                face,
                area: 1.,
                ratio: 0.1,
            })
            .collect();
        let pos = [0.; 21];
        let disconnected = [0, 1, 2, 2, 1, 3, 3, 4, 5, 5, 4, 6];
        observe(
            &mut best,
            Kind::Compression,
            0,
            &hits,
            4.,
            &pos,
            &disconnected,
        );
        assert!(best.is_none());
        let connected = [0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5];
        observe(
            &mut best,
            Kind::Compression,
            0,
            &hits,
            1e6,
            &pos,
            &connected,
        );
        assert!(best.is_none());
        observe(&mut best, Kind::Compression, 0, &hits, 4., &pos, &connected);
        assert!(best.unwrap().warning);
    }

    #[test]
    fn flags_report_exact_baked_keys_and_measured_regions() {
        let recipe =
            gb_core::Recipe::from_value(crate::ops::new_recipe("pulse", "blank").unwrap()).unwrap();
        let asset = gb_rig::assemble(
            &recipe,
            &gb_rig::AssembleOptions {
                voxel: Some(0.04),
                ..Default::default()
            },
        )
        .unwrap();
        let clip = Clip {
            name: "pulse".into(),
            duration: 1.,
            times: vec![0., 0.137, 1.],
            tracks: vec![Track {
                bone: 0,
                channel: Channel::Scale(vec![[1.; 3], [0.4; 3], [3.; 3]]),
            }],
            report: json!({}),
        };
        let found = find(&asset, &[clip]);
        assert_eq!(found.len(), 2);
        let c = &found[0].flag;
        assert_eq!(c["kind"], "compression");
        assert_eq!(c["severity"], "warning");
        assert_eq!(c["frame"], 1);
        assert_eq!(c["peakTime"], 0.137_f32 as f64);
        assert!((c["areaRatio"].as_f64().unwrap() - 0.16).abs() < 1e-4);
        assert!(c["bone"].is_string());
        assert_ne!(c["restAt"], c["at"]);
        assert_eq!(c["triangles"], found[0].faces.len());
        assert!(c.get("pass").is_none());
        let s = &found[1].flag;
        assert_eq!(s["kind"], "stretch");
        assert_eq!(s["frame"], 2);
        assert!((s["stretchRatio"].as_f64().unwrap() - 3.).abs() < 1e-4);
    }
}
