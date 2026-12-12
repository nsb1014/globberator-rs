//! Visualize measured clipping on the dense animated recipe. The marker is
//! attached to the actual median sample even when it is hidden inside a mesh.
use crate::{diag, gates};
use anyhow::{ensure, Result};
use gb_core::{math::*, Recipe};
use gb_render::{camera_for, contact_sheet, from_asset, render, Camera, Image, Options};
use serde_json::{json, Value};
use std::path::Path;

/// Each row pairs the posed creature with an isolated view of the two regions.
/// No detected events still yields a labelled rest view.
pub fn inspect(
    recipe: &Recipe,
    out: &Path,
    clips: Option<Vec<String>>,
    top: usize,
) -> Result<Value> {
    ensure!(
        (1..=12).contains(&top),
        "inspect --top must be 1 through 12"
    );
    ensure!(
        clips.as_ref().is_none_or(|c| !c.is_empty()),
        "inspect needs a nonempty clip selection"
    );
    let asset = gb_rig::assemble(recipe, &Default::default())?;
    let clips = gb_motion::build_clips(&asset, recipe, clips.as_deref())?;
    ensure!(!clips.is_empty(), "no clips to inspect");
    let voxel = asset.report["voxel"].as_f64().unwrap();
    let clipping = diag::clipping(&asset, &clips, 15.0, 6, voxel);
    let mut events = gates::clipping_flags(&clipping);
    events.sort_by(|a, b| {
        b["depthOfHeight"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["depthOfHeight"].as_f64().unwrap())
    });
    let count = events.len();
    events.truncate(top);

    let owner = diag::dominant_bone(&asset);
    let (lo, hi) = asset.bounds();
    let opts = Options {
        width: 540,
        height: 360,
        ground: false,
        ..Default::default()
    };
    let aspect = opts.width as f64 / opts.height as f64;
    let mut tiles = vec![];
    for (i, e) in events.iter_mut().enumerate() {
        let clip = clips.iter().find(|c| e["clip"] == c.name).unwrap();
        let time = e["peakTime"].as_f64().unwrap();
        let mut scene = from_asset(&asset, Some(clip), time, None)?;
        let (min, max) = scene.bounds();
        let bone = e["bone"].as_str().unwrap();
        let src = asset.bone_index[bone];
        let into = e["into"].as_str();
        let other = into.map(|n| asset.bone_index[n]);
        let mesh = &mut scene.meshes[0];
        let v = e["medianVertex"].as_u64().unwrap() as usize;
        let at = [0, 1, 2].map(|k| mesh.positions[3 * v + k] as f64);
        let cam = camera_for("three_quarter", min, max, None, None, aspect);
        let mut overview = render(&scene.meshes, &cam, &opts);
        mark(&mut overview, &cam, at);
        tiles.push((
            label(&format!(
                "#{} {} {:.4}s  {:.1}% deep",
                i + 1,
                clip.name,
                time,
                100.0 * e["depthOfHeight"].as_f64().unwrap()
            )),
            overview,
        ));

        // Remove unrelated skin, including foreground occluders. Keep boundary
        // triangles to avoid losing isolated contact points at ownership seams.
        let mesh = &mut scene.meshes[0];
        let selected = |b| b == src || Some(b) == other;
        mesh.indices = mesh
            .indices
            .chunks_exact(3)
            .filter(|tri| tri.iter().any(|&j| selected(owner[j as usize])))
            .flatten()
            .copied()
            .collect();
        for (j, rgb) in mesh.colors.chunks_exact_mut(3).enumerate() {
            if owner[j] == src {
                let below = other.is_none() && (mesh.positions[3 * j + 1] as f64) < lo[1];
                rgb.copy_from_slice(if below {
                    &[1., 0., 0.]
                } else {
                    &[1., 0.26, 0.02]
                });
            } else if Some(owner[j]) == other {
                rgb.copy_from_slice(&[0.02, 0.38, 1.]);
            }
        }
        // Look across the contact normal to expose the intersection in profile.
        let n = [0, 1, 2].map(|k| mesh.normals[3 * v + k] as f64);
        let tangent = cross(n, [0., 1., 0.]);
        let dir = if other.is_none() || len(tangent) < 1e-6 {
            [1., 0., 0.]
        } else {
            norm(tangent)
        };
        let radius = (0.15 * (hi[1] - lo[1]))
            .max(voxel * 6.)
            .max(2. * e["depth"].as_f64().unwrap());
        let d = radius / 15f64.to_radians().sin();
        let close = Camera {
            eye: add(at, scale(dir, d)),
            target: at,
            near: d * 0.01,
            far: d * 10.,
            fov_deg: 30.,
        };
        let mut detail = render(&scene.meshes, &close, &opts);
        mark(&mut detail, &close, at);
        tiles.push((
            label(&format!("{bone} / {}", into.unwrap_or("below ground"))),
            detail,
        ));
        e["at"] = json!(at);
        e["row"] = json!(i + 1);
    }
    let title = if tiles.is_empty() {
        let rest = from_asset(&asset, None, 0., None)?;
        let cam = camera_for("three_quarter", lo, hi, None, None, aspect);
        tiles.push(("Rest pose".into(), render(&rest.meshes, &cam, &opts)));
        "No qualifying clipping in sampled frames"
    } else {
        "Orange / blue = bone regions   Red = below floor   Ring = median depth sample"
    };
    std::fs::create_dir_all(out)?;
    let file = out.join("inspect.png");
    contact_sheet(&tiles, 2, Some(title)).save(&file)?;
    let result = json!({"contactSheet": file, "events":events, "eventCount": count,
        "clips":clips.iter().map(|c| &c.name).collect::<Vec<_>>(), "units":"recipe"});
    std::fs::write(
        out.join("inspect.json"),
        crate::jsfmt::pretty(&result) + "\n",
    )?;
    Ok(result)
}

fn label(s: &str) -> String {
    s.chars().take(43).collect()
}

// Match the perspective projection in gb_render::raster. Draw over any
// foreground skin so the measured point is visible even when fully buried.
fn mark(img: &mut Image, cam: &Camera, p: V3) {
    let fwd = norm(sub(cam.target, cam.eye));
    let right = norm(cross(fwd, [0., 1., 0.]));
    let up = cross(right, fwd);
    let offset = sub(p, cam.eye);
    let size = img.h as f64 * 0.5 / (0.5 * cam.fov_deg.to_radians()).tan() / dot(offset, fwd);
    let x = (img.w as f64 * 0.5 + size * dot(offset, right)).round() as i32;
    let y = (img.h as f64 * 0.5 - size * dot(offset, up)).round() as i32;
    for dy in -10..=10 {
        for dx in -10..=10 {
            let d2 = dx * dx + dy * dy;
            if (36..=100).contains(&d2) {
                let color = if (49..=81).contains(&d2) {
                    [255, 241, 95]
                } else {
                    [30, 25, 20]
                };
                img.set((x + dx) as usize, (y + dy) as usize, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_walk_marks_a_measured_frame() {
        let recipe = Recipe::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json"),
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("gb-inspect-{}", std::process::id()));
        let report = inspect(&recipe, &dir, Some(vec!["walk".into()]), 1).unwrap();
        let e = &report["events"][0];
        assert_eq!(e["clip"], "walk", "{report}");
        let peak = e["peakTime"].as_f64().unwrap();
        assert!(e["from"].as_f64().unwrap() <= peak && peak <= e["to"].as_f64().unwrap());
        let bytes = std::fs::read(dir.join("inspect.png")).unwrap();
        let (w, h, pixels) = Image::load_png(&bytes).unwrap();
        assert_eq!((w, h), (1080, 388));
        assert!(pixels.chunks_exact(4).any(|c| c[..3] == [255, 241, 95]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
