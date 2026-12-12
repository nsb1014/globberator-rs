//! Articulate a rest skeleton directly, independent of all clips, gait logic,
//! joint limits and springs. All comparisons use the same mesh and camera.
use crate::{diag, rom};
use anyhow::{ensure, Context, Result};
use gb_core::{math::*, Recipe};
use gb_game::bvh::Bvh;
use gb_motion::{anim::m3::euler, skin_vertices, Poser};
use gb_render::{camera_for, contact_sheet, render, GlbAsset, Options, RenderMesh};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

type Rotations = BTreeMap<String, V3>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    poses: Vec<Pose>,
    #[serde(default)]
    individual: bool,
    #[serde(default = "default_views")]
    views: Vec<String>,
    glb: Option<PathBuf>,
    lod: Option<usize>,
}

fn default_views() -> Vec<String> {
    vec!["side".into(), "three_quarter".into()]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pose {
    name: String,
    rotations: Rotations,
    #[serde(default)]
    mirror: bool,
}

// Expand each command into a paired control before isolating controls. In
// world-aligned rest frames reflecting the rotation across X preserves the X
// angle and reverses Y and Z (rotation axes are axial vectors).
fn rows(spec: &Spec) -> Result<Vec<(String, Rotations)>> {
    ensure!(!spec.poses.is_empty(), "supply at least one pose");
    ensure!(
        !spec.views.is_empty()
            && spec.views.iter().all(|v| matches!(
                v.as_str(),
                "side" | "front" | "rear" | "top" | "three_quarter"
            )),
        "views must contain one or more of side, front, rear, top, three_quarter"
    );
    let mut rows = vec![("rest".into(), Rotations::new())];
    for pose in &spec.poses {
        let name = &pose.name;
        ensure!(
            !name.trim().is_empty() && !pose.rotations.is_empty(),
            "each pose needs a name and rotations"
        );
        let mut combined = Rotations::new();
        for (bone, &[x, y, z]) in &pose.rotations {
            let mut control = Rotations::from([(bone.clone(), [x, y, z])]);
            if pose.mirror {
                let other = bone
                    .strip_suffix("_L")
                    .map(|b| format!("{b}_R"))
                    .or_else(|| bone.strip_suffix("_R").map(|b| format!("{b}_L")));
                if let Some(other) = other {
                    ensure!(
                        !pose.rotations.contains_key(&other),
                        "{name}: supply just one side of {bone} with mirror"
                    );
                    control.insert(other, [x, -y, -z]);
                }
            }
            if spec.individual && pose.rotations.len() > 1 {
                rows.push((format!("{name} / {bone}"), control.clone()));
            }
            combined.extend(control);
        }
        rows.push((name.clone(), combined));
    }
    ensure!(
        rows.len() * spec.views.len() <= 64,
        "split this sheet into batches of up to 64 tiles, including rest"
    );
    for (i, (name, _)) in rows.iter().enumerate() {
        ensure!(
            !rows[..i].iter().any(|(s, _)| s == name),
            "duplicate pose label {name:?}"
        );
    }
    Ok(rows)
}

fn rotation(angles: V3) -> Quat {
    let [x, y, z] = angles.map(f64::to_radians);
    euler(x, y, z).to_quat()
}

// Keep only one posed mesh alive at a time, even for fine clay.
fn source(
    recipe: &Recipe,
    spec: &Spec,
) -> Result<Box<dyn FnMut(&Rotations) -> Result<RenderMesh>>> {
    if let Some(path) = &spec.glb {
        let lod = spec.lod.unwrap_or(0);
        let mut file =
            GlbAsset::load(&fs::read(path).with_context(|| path.display().to_string())?)?;
        let doc = &file.glb.json;
        let meta = &doc["scenes"][0]["extras"]["globberator"];
        ensure!(
            meta["format"] == "globberator3js.asset" && meta["name"] == recipe.name(),
            "expected a Globberator export of {}",
            recipe.name()
        );
        let joints = doc["skins"][0]["joints"]
            .as_array()
            .context("missing GLB skin")?;
        let mut bones = BTreeMap::new();
        for joint in joints {
            let i = joint.as_u64().context("invalid skin joint")? as usize;
            let node = &doc["nodes"][i];
            ensure!(
                node.get("rotation").is_none() && node.get("matrix").is_none(),
                "expected world-aligned bind frames"
            );
            bones.insert(
                node["name"]
                    .as_str()
                    .context("unnamed GLB joint")?
                    .to_owned(),
                i,
            );
        }
        return Ok(Box::new(move |angles| {
            let mut changed = vec![];
            for (bone, &a) in angles {
                let &i = bones
                    .get(bone)
                    .with_context(|| format!("unknown skin joint {bone:?} in GLB"))?;
                file.glb.json["nodes"][i]["rotation"] = json!(rotation(a));
                changed.push(i);
            }
            let scene = file.scene(lod, None, 0., true)?;
            for i in changed {
                file.glb.json["nodes"][i]
                    .as_object_mut()
                    .unwrap()
                    .remove("rotation");
            }
            ensure!(
                scene.meshes.len() == 1,
                "expected one primitive per Globberator LOD"
            );
            Ok(scene.meshes.into_iter().next().unwrap())
        }));
    }
    ensure!(spec.lod.is_none(), "lod requires a glb path");
    let asset = gb_rig::assemble(recipe, &Default::default())?;
    let mut poser = Poser::new(&asset);
    Ok(Box::new(move |angles| {
        poser.reset();
        for (bone, &a) in angles {
            let &b = asset
                .bone_index
                .get(bone)
                .with_context(|| format!("unknown recipe bone {bone:?}"))?;
            poser.q[b] = rotation(a);
        }
        let (q, p) = poser.world_all();
        let mats = q.into_iter().map(quat_to_mat3).collect::<Vec<_>>();
        let (positions, normals) = skin_vertices(&asset, &mats, &p);
        Ok(RenderMesh {
            positions,
            normals,
            indices: asset.indices.clone(),
            colors: asset.colors.clone(),
            ..Default::default()
        })
    }))
}

fn point(mesh: &RenderMesh, i: usize) -> V3 {
    [0, 1, 2].map(|k| mesh.positions[i * 3 + k] as f64)
}

fn inside(mesh: &RenderMesh, h: f64) -> Vec<bool> {
    diag::inside_set(
        &Bvh::new(&mesh.positions, &mesh.indices),
        &mesh.positions,
        &mesh.normals,
        h,
    )
}

pub fn pose(recipe: &Recipe, spec: &Value, out: &Path) -> Result<Value> {
    let spec: Spec = serde_json::from_value(spec.clone()).context("rig pose spec")?;
    let poses = rows(&spec)?;
    let mut sample = source(recipe, &spec)?;
    let rest = sample(&poses[0].1)?;
    let (mut lo, mut hi) = gb_rig::asset::bounds_of(&rest.positions);
    let height = (hi[1] - lo[1]).max(1e-9);
    let embedded = inside(&rest, height);
    let distance =
        |m: &RenderMesh, a: u32, b: u32| len(sub(point(m, a as usize), point(m, b as usize)));
    let mut edges = diag::edges(&rest.indices)
        .into_iter()
        .map(|(a, b)| (a, b, distance(&rest, a, b)))
        .collect::<Vec<_>>();
    ensure!(!edges.is_empty(), "empty mesh");
    edges.sort_by(|a, b| a.2.total_cmp(&b.2));
    let cutoff = (edges[edges.len() / 2].2 * 0.25).max(f64::EPSILON);
    edges.retain(|e| e.2 >= cutoff);
    let open = rom::open_edges(&rest.indices);
    let volume = rom::mesh_volume(&rest.positions, &rest.indices);
    let mut results = vec![];
    for (row, (name, angles)) in poses.iter().enumerate().skip(1) {
        let mesh = sample(angles).with_context(|| format!("pose {name}"))?;
        let (min, max) = gb_rig::asset::bounds_of(&mesh.positions);
        for k in 0..3 {
            lo[k] = lo[k].min(min[k]);
            hi[k] = hi[k].max(max[k]);
        }
        let mut stretch = (1., None);
        let mut pinch = (1., None);
        for &(a, b, d) in &edges {
            let ratio = distance(&mesh, a, b) / d;
            let midpoint = || lerp3(point(&rest, a as usize), point(&rest, b as usize), 0.5);
            if ratio > stretch.0 {
                stretch = (ratio, Some(midpoint()));
            }
            if ratio < pinch.0 {
                pinch = (ratio, Some(midpoint()));
            }
        }
        let displacement = (0..embedded.len())
            .map(|v| len(sub(point(&mesh, v), point(&rest, v))))
            .fold(0., f64::max);
        let buried = inside(&mesh, height)
            .into_iter()
            .zip(&embedded)
            .filter(|(now, before)| *now && !**before)
            .count();
        let volume_change = (open == 0 && volume.abs() > 1e-15)
            .then(|| rom::mesh_volume(&mesh.positions, &mesh.indices) / volume - 1.);
        results.push(json!({
            "name": name, "row": row+1, "rotations": angles,
            "maxStretch": stretch.0, "maxStretchAtRest": stretch.1,
            "maxPinch": pinch.0, "maxPinchAtRest": pinch.1,
            "newlyBuriedVertices": buried, "maxDisplacement": displacement, "volumeChange": volume_change,
        }));
    }
    let opts = Options {
        width: 540,
        height: 360,
        ground: false,
        ..Default::default()
    };
    let mut tiles = vec![];
    for (i, (name, angles)) in poses.iter().enumerate() {
        let mesh = sample(angles)?;
        for view in &spec.views {
            let cam = camera_for(
                view,
                lo,
                hi,
                None,
                None,
                opts.width as f64 / opts.height as f64,
            );
            let label = format!("{} {view}  {name}", i + 1)
                .chars()
                .take(43)
                .collect::<String>();
            tiles.push((label, render(std::slice::from_ref(&mesh), &cam, &opts)));
        }
    }
    fs::create_dir_all(out)?;
    let sheet = out.join("pose.png");
    let title = if spec.glb.is_some() {
        format!("Manual articulation  LOD {}", spec.lod.unwrap_or(0))
    } else {
        "Manual articulation  dense clay".to_string()
    };
    contact_sheet(&tiles, spec.views.len(), Some(&title)).save(&sheet)?;
    let report = json!({
        "contactSheet": sheet, "views": spec.views, "poses": results, "glb": spec.glb,
        "lod": spec.glb.as_ref().map(|_| spec.lod.unwrap_or(0)),
        "units": if spec.glb.is_some() {"meters"} else {"recipe"},
        "vertices": embedded.len(), "openEdges": open,
        "embeddedAtRest": embedded.iter().filter(|&&b| b).count(),
    });
    fs::write(out.join("pose.json"), crate::jsfmt::pretty(&report) + "\n")?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_pose_works_without_motion_and_on_exported_lod() {
        let mut recipe = Recipe::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json"),
        )
        .unwrap();
        recipe.0["clay"]["voxel"] = json!(0.024);
        recipe.0["motion"] = json!({"include":["invalid_motion_must_not_run"]});
        let out = std::env::temp_dir().join(format!("gb-manuallod-{}", std::process::id()));
        let mut spec = json!({
            "individual":true,"views":["side"],
            "poses":[{"name":"fold","mirror":true,"rotations":{"fore_upper_L":[20,7,3],"head":[0,25,0]}},
                     {"name":"reset","rotations":{"head":[0,0,0]}}]
        });
        let report = pose(&recipe, &spec, &out).unwrap();
        assert_eq!(
            report["poses"][2]["rotations"]["fore_upper_R"],
            json!([20., -7., -3.])
        );
        assert_eq!(report["poses"][2]["row"], 4);
        assert!(report["poses"][2]["maxStretch"].as_f64().unwrap() > 1.01);
        assert_eq!(report["poses"][3]["maxDisplacement"], 0.);
        let (w, h, _) =
            gb_render::Image::load_png(&fs::read(out.join("pose.png")).unwrap()).unwrap();
        assert_eq!((w, h), (540, 360 * 5 + 28));

        let built = crate::build_asset(
            &recipe,
            &crate::BuildOptions {
                anim: false,
                texture: 256,
                ao_rays: 1,
                triangles: vec![6000, 3000],
                ..Default::default()
            },
        )
        .unwrap();
        let path = out.join("model.glb");
        fs::write(&path, &built.glb).unwrap();
        spec["glb"] = json!(path);
        spec["lod"] = json!(1);
        let lod = pose(&recipe, &spec, &out).unwrap();
        assert_eq!(lod["vertices"], built.sidecar["lods"][1]["vertices"]);
        assert!(lod["poses"][2]["maxDisplacement"].as_f64().unwrap() > 0.01);
        assert_eq!(lod["poses"][3]["maxDisplacement"], 0.);
        assert_eq!(fs::read(path).unwrap(), built.glb);
        spec["lod"] = json!(2);
        assert!(pose(&recipe, &spec, &out).is_err());
        fs::remove_dir_all(out).unwrap();
    }

    #[test]
    fn conflicting_mirrors_are_rejected() {
        let spec = serde_json::from_value(json!({"poses":[{"name":"pair","mirror":true,
            "rotations":{"foot_L":[1,0,0],"foot_R":[2,0,0]}}]}))
        .unwrap();
        assert!(rows(&spec).is_err());
    }
}
