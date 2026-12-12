//! Repeatable inspection sheets in recipe coordinates. Numbers refer to bone
//! heads in the assembled skeleton, before export sockets are appended.
use crate::{diag, render::joint_camera, rom};
use anyhow::{ensure, Context, Result};
use gb_core::{math::*, Recipe};
use gb_render::{
    contact_sheet, from_asset, raster::render_orthographic, render, Camera, Image, Options,
};
use gb_rig::Asset;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

const SIZE: usize = 600;
type Point = [i32; 2];
type Color = [u8; 3];
const INK: Color = [21, 40, 57];
const TEAL: Color = [15, 112, 111];
const ORANGE: Color = [164, 62, 19];
const WHITE: Color = [255; 3];

struct View {
    name: &'static str,
    right: V3,
    up: V3,
}
const FRONT: View = View {
    name: "Front    right +X   up +Y",
    right: [1., 0., 0.],
    up: [0., 1., 0.],
};
const SIDE: View = View {
    name: "Side     right -Z   up +Y",
    right: [0., 0., -1.],
    up: [0., 1., 0.],
};
const TOP: View = View {
    name: "Top      right +X   up -Z",
    right: [1., 0., 0.],
    up: [0., 0., -1.],
};

impl View {
    fn camera(&self, center: V3, extent: f64) -> Camera {
        Camera {
            target: center,
            eye: add(center, scale(cross(self.right, self.up), extent * 2.)),
            near: extent / 10.,
            far: extent * 5.,
            fov_deg: 30.,
        }
    }
    fn project(&self, p: V3, center: V3, extent: f64) -> Point {
        let d = scale(sub(p, center), SIZE as f64 / extent);
        let half = SIZE as f64 * 0.5;
        [
            (half + dot(d, self.right)).round() as i32,
            (half - dot(d, self.up)).round() as i32,
        ]
    }
}

fn line(img: &mut Image, a: Point, b: Point, color: Color, radius: i32) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let steps = dx.abs().max(dy.abs()).max(1);
    for i in 0..=steps {
        let x = a[0] + i * dx / steps;
        let y = a[1] + i * dy / steps;
        for j in -radius..=radius {
            for k in -radius..=radius {
                img.set((x + j) as usize, (y + k) as usize, color);
            }
        }
    }
}

// Search outward from each joint for an unoccupied label position. Even
// when two bones project to one point, each keeps a separate leader.
fn label_position(p: Point, used: &[Point], joints: &[Point]) -> Option<Point> {
    for r in 1i32..=26 {
        for i in -r..=r {
            for j in -r..=r {
                if i.abs().max(j.abs()) != r {
                    continue;
                }
                let [x, y] = [p[0] + i * 23, p[1] + j * 20];
                if !(34..SIZE as i32 - 34).contains(&x) || !(40..SIZE as i32 - 13).contains(&y) {
                    continue;
                }
                if used
                    .iter()
                    .any(|[u, v]| (x - u).abs() < 44 && (y - v).abs() < 23)
                {
                    continue;
                }
                if joints
                    .iter()
                    .any(|[u, v]| (x - u).abs() < 23 && (y - v).abs() < 14)
                {
                    continue;
                }
                return Some([x, y]);
            }
        }
    }
    None
}

fn overlay(img: &mut Image, asset: &Asset, points: &[Point], selected: &[usize]) {
    for (i, b) in asset.bones.iter().enumerate() {
        if let Some(p) = b.parent {
            line(img, points[p], points[i], WHITE, 2);
            line(img, points[p], points[i], INK, 1);
        }
    }
    let mut places = Vec::new();
    let mut labels = vec![];
    for i in selected
        .iter()
        .copied()
        .chain((0..points.len()).filter(|i| !selected.contains(i)))
    {
        let p = points[i];
        let color = if selected.contains(&i) { ORANGE } else { TEAL };
        line(img, p, p, WHITE, 5);
        line(img, p, p, color, 3);
        if let Some(at) = label_position(p, &places, points) {
            line(img, p, at, color, 0);
            places.push(at);
            labels.push((at, color, (i + 1).to_string()));
        }
    }
    for ([x, y], color, id) in labels {
        let half = id.len() * 6;
        img.fill(
            x as usize - half - 3,
            y as usize - 10,
            half * 2 + 6,
            20,
            color,
        );
        img.text(x as usize - half, y as usize - 7, &id, 2, WHITE);
    }
}

fn mirror(asset: &Asset, name: &str) -> Option<usize> {
    let other = if let Some(s) = name.strip_suffix("_L") {
        format!("{s}_R")
    } else {
        format!("{}_L", name.strip_suffix("_R")?)
    };
    asset.bone_index.get(&other).copied()
}

fn inventory(asset: &Asset, sweep: &[rom::Joint]) -> (Vec<Value>, Vec<[usize; 2]>) {
    let mut stats = vec![(0usize, 0f32); asset.bones.len()];
    for (&i, &weight) in asset.skin_index.iter().zip(&asset.skin_weight) {
        if weight > 0. {
            let s = &mut stats[i as usize];
            s.0 += 1;
            s.1 = s.1.max(weight);
        }
    }
    let mut pairs = vec![];
    let joints=asset.bones.iter().enumerate().map(|(i,b)| {
        let mirrored=mirror(asset,&b.name);
        if let Some(k)=mirrored.filter(|&k| k>i) {pairs.push([i+1,k+1]);}
        let name=|p:usize|asset.bones[p].name.as_str();
        let j=sweep.iter().find(|j|j.bone==i);
        json!({"id":i+1, "name":b.name, "parent":b.parent.map(name), "parentId":b.parent.map(|p|p+1),
               "mirror":mirrored.map(name), "mirrorId":mirrored.map(|m|m+1),
               "rest":sub(b.rest,[0.,asset.ground,0.]), "groundedRest":b.rest,
               "weightedVertices":stats[i].0,"maxWeight":stats[i].1,
               "axes":j.map(|j|json!({"bend":j.poses[0].0,"side":j.poses[2].0,"twist":j.poses[4].0})),
               "range":j.map(|j|j.range)})
    }).collect();
    (joints, pairs)
}

fn select(
    asset: &Asset,
    names: Option<Vec<String>>,
    top: usize,
    summary: &Value,
) -> Result<Vec<usize>> {
    ensure!(
        (1..=12).contains(&top),
        "rig inspect --top must be 1 through 12"
    );
    if let Some(names) = names {
        ensure!(
            (1..=12).contains(&names.len()),
            "choose 1 through 12 joints"
        );
        let mut seen = HashSet::new();
        return names
            .iter()
            .map(|n| {
                ensure!(seen.insert(n), "duplicate joint {n}");
                asset.bone_index.get(n).copied().with_context(|| {
                    format!("unknown joint {n}. Use describe RECIPE for bone names")
                })
            })
            .collect();
    }
    let mut selected: Vec<_> = summary["joints"]
        .as_array()
        .unwrap()
        .iter()
        .take(top)
        .map(|j| asset.bone_index[j["bone"].as_str().unwrap()])
        .collect();
    if selected.is_empty() {
        selected.extend(
            (0..asset.bones.len())
                .filter(|&b| asset.bones[b].parent.is_some())
                .take(top),
        );
    }
    ensure!(!selected.is_empty(), "no joints available");
    Ok(selected)
}

/// Render four sheets plus a machine-readable index. All output names are fixed
/// so arbitrary bone names remain safe to display.
pub fn inspect(
    recipe: &Recipe,
    out: &Path,
    joints: Option<Vec<String>>,
    top: usize,
) -> Result<Value> {
    let asset = gb_rig::assemble(recipe, &Default::default())?;
    let (sweep, clip, summary) = rom::sweep(&asset, recipe, &diag::appendages(recipe, &asset));
    let selected = select(&asset, joints, top, &summary)?;
    let (index, pairs) = inventory(&asset, &sweep);
    let (mut lo, mut hi) = asset.bounds();
    for b in &asset.bones {
        for i in 0..3 {
            lo[i] = lo[i].min(b.rest[i]);
            hi[i] = hi[i].max(b.rest[i]);
        }
    }
    let center = lerp3(lo, hi, 0.5);
    let extent = sub(hi, lo).into_iter().fold(1e-6, f64::max) * 1.22;
    let mut rest = from_asset(&asset, None, 0., None)?;
    let options = |width, height| Options {
        width,
        height,
        ground: false,
        ..Default::default()
    };
    let mut clay = vec![];
    let mut skeleton = vec![];
    for view in [FRONT, SIDE, TOP] {
        let mut image = render_orthographic(
            &rest.meshes,
            &view.camera(center, extent),
            &options(SIZE, SIZE),
            extent,
        );
        clay.push((view.name.to_string(), image.clone()));
        let points: Vec<_> = asset
            .bones
            .iter()
            .map(|b| view.project(b.rest, center, extent))
            .collect();
        overlay(&mut image, &asset, &points, &selected);
        skeleton.push((view.name.to_string(), image));
    }

    let mut weights = vec![];
    let mut articulation = vec![];
    let mut details = vec![];
    for &b in &selected {
        let name = &asset.bones[b].name;
        let label = format!("#{} {name}", b + 1);
        let w: Vec<f32> = (0..asset.vertex_count())
            .map(|v| {
                (4 * v..4 * v + 4)
                    .filter(|&k| asset.skin_index[k] as usize == b)
                    .map(|k| asset.skin_weight[k])
                    .sum()
            })
            .collect();
        rest.meshes[0].heat = Some(w);
        let side = if asset.bones[b].rest[0] < 0. {
            View {
                name: "Side from -X",
                right: [0., 0., 1.],
                up: SIDE.up,
            }
        } else {
            SIDE
        };
        for (v, view) in [FRONT, side, TOP].iter().enumerate() {
            let title = if v == 0 {
                label.chars().take(30).collect()
            } else {
                view.name.into()
            };
            let image = render_orthographic(
                &rest.meshes,
                &view.camera(center, extent),
                &options(380, 380),
                extent,
            );
            weights.push((title, image));
        }
        let tested = sweep.iter().position(|j| j.bone == b);
        let row = summary["joints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["bone"] == *name);
        details.push(json!({"id":b+1,"name":name,"rom":row}));
        let cam = joint_camera(&asset, name).unwrap_or_else(|_| FRONT.camera(center, extent));
        for t in 0..=6 {
            let mut img = Image::new(244, 214, [245, 244, 240]);
            let title = if t == 0 {
                label.chars().take(19).collect()
            } else if let Some(k) = tested {
                format!(
                    "{} {:+.0} deg",
                    rom::POSES[t - 1],
                    sweep[k].poses[t - 1].1.to_degrees()
                )
            } else {
                "Unscored".into()
            };
            if t == 0 || tested.is_some() {
                let time = if t == 0 {
                    0.
                } else {
                    rom::pose_time(tested.unwrap(), t - 1)
                };
                let scene = from_asset(&asset, Some(&clip), time, None)?;
                let tile = render(&scene.meshes, &cam, &options(244, 192));
                img.blit(&tile, 0, 22);
            }
            articulation.push((title, img));
        }
    }
    std::fs::create_dir_all(out)?;
    let save = |file: &str, tiles: &[(String, Image)], cols, title: &str| -> Result<_> {
        let path = out.join(file);
        contact_sheet(tiles, cols, Some(title)).save(&path)?;
        Ok(path)
    };
    let report = json!({
        "contactSheet":save("skeleton.png",&skeleton,3,"Joint IDs    Orange = selected    Teal = other    Lines connect parents")?,
        "claySheet":save("clay.png",&clay,3,"Rest clay   /   Orthographic   /   Equal scale")?,
        "weightSheet":save("weights.png",&weights,3,"Bone weights     Blue 0   Green 0.5   Red 1    /    Front   Side   Top")?,
        "articulationSheet":save("articulation.png",&articulation,7,"Rest    /    Bend    /    Side    /    Twist     -     Single joint sweep in degrees")?,
        "groundShift":asset.ground,"units":"recipe","joints":index,"mirrorPairs":pairs,"selected":details,
        "axes":{"x":"left","y":"up","z":"forward"},
        "orthographic":{"center":sub(center,[0.,asset.ground,0.]),"extent":extent},
    });
    std::fs::write(out.join("rig.json"), crate::jsfmt::pretty(&report) + "\n")?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orthographic_size_and_overlays_ignore_depth() {
        let cam = FRONT.camera([0.; 3], 2.);
        let opts = Options {
            width: 64,
            height: 64,
            ground: false,
            shadows: false,
            ..Default::default()
        };
        let draw = |z| {
            let mesh = gb_render::RenderMesh {
                positions: vec![-0.5, -0.5, z, 0.5, -0.5, z, 0., 0.5, z],
                indices: vec![0, 1, 2],
                normals: [0., 0., 1.].repeat(3),
                ..Default::default()
            };
            render_orthographic(&[mesh], &cam, &opts, 2.)
        };
        let front = draw(1.);
        assert_ne!(front.get(32, 32), front.get(0, 0));
        assert_eq!(front.px, draw(-1.).px);
        let c = [0.; 3];
        assert_eq!(TOP.project([0.5, 3., 0.5], c, 2.), [450, 450]);
        assert_eq!(SIDE.project([4., 0.5, 0.5], c, 2.), [150, 150]);
        let p = [200, 200];
        let first = label_position(p, &[], &[p, p]).unwrap();
        assert_ne!(label_position(p, &[first], &[p, p]).unwrap(), first);
    }

    #[test]
    fn inspect_indexes_pairs_and_renders_selected_bone() {
        let recipe = Recipe::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json"),
        )
        .unwrap();
        let out = std::env::temp_dir().join(format!("gb-rig-inspect-{}", std::process::id()));
        let report = inspect(&recipe, &out, Some(vec!["fore_lower_L".into()]), 4).unwrap();
        let n = report["selected"][0]["id"].as_u64().unwrap() as usize;
        let row = &report["joints"][n - 1];
        assert_eq!(row["name"], "fore_lower_L");
        assert_eq!(row["mirror"], "fore_lower_R");
        assert_eq!(row["parent"], "fore_upper_L");
        assert_eq!(row["axes"]["bend"].as_array().unwrap().len(), 3);
        let shift = row["groundedRest"][1].as_f64().unwrap() - row["rest"][1].as_f64().unwrap();
        assert!((shift - report["groundShift"].as_f64().unwrap()).abs() < 1e-9);
        for key in [
            "contactSheet",
            "claySheet",
            "weightSheet",
            "articulationSheet",
        ] {
            let data = std::fs::read(report[key].as_str().unwrap()).unwrap();
            let (_, _, pixels) = Image::load_png(&data).unwrap();
            assert!(pixels.chunks_exact(4).any(|c| c[..3] != pixels[..3]));
        }
        std::fs::remove_dir_all(out).unwrap();
    }
}
