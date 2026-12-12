//! Edit the structure that grows the clay, or move a pivot on the existing sculpt.
use anyhow::{ensure, Context, Result};
use gb_core::{json as j, math::*, Recipe};
use serde_json::{json, Value};
use std::{fs, io::Write, path::Path};

fn mirrored([x, y, z]: V3) -> V3 {
    [-x, y, z]
}

fn partner(name: &str) -> Option<String> {
    name.strip_suffix("_L")
        .map(|s| format!("{s}_R"))
        .or_else(|| name.strip_suffix("_R").map(|s| format!("{s}_L")))
}

// A custom sculpt stores its control points in the limb frame, separately
// from segment lengths. Move each point by the displacement at its closest
// point on the old chain. Keep radii, widths and cross sections intact.
fn move_control(point: &mut Value, joints: &[V3], index: usize, delta: V3) -> Result<()> {
    let p = j::v3(point).context("expected a shape control point")?;
    let mut closest = f64::INFINITY;
    let mut weight = 0.;
    for (k, pair) in joints.windows(2).enumerate() {
        let d = sub(pair[1], pair[0]);
        let t = clamp(dot(sub(p, pair[0]), d) / dot(d, d).max(1e-18), 0., 1.);
        let distance = len(sub(p, lerp3(pair[0], pair[1], t)));
        if distance < closest {
            closest = distance;
            weight = if k >= index {
                1.
            } else if k + 1 == index {
                t
            } else {
                0.
            };
        }
    }
    for (k, x) in add(p, scale(delta, weight)).into_iter().enumerate() {
        point[k] = json!(x);
    }
    Ok(())
}

pub(crate) fn construct(
    recipe: &mut Recipe,
    asset: &gb_rig::Asset,
    bone: &str,
    delta: V3,
    mirror: bool,
) -> Result<()> {
    if let Some((l, i)) = asset
        .layout
        .limbs
        .iter()
        .find_map(|(_, l)| l.bones.iter().position(|b| b == bone).map(|i| (l, i)))
    {
        ensure!(
            l.suffix.is_empty() || mirror,
            "paired limbs share a construction recipe. Pass --mirror or edit one pivot instead"
        );
        let item = recipe.0["limbs"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["uid"] == l.uid)
            .unwrap();
        let local = |v| if l.side < 0. { mirrored(v) } else { v };
        let delta = local(delta);
        if i == 0 {
            item["rootOffset"] = json!(add(j::v3k(item, "rootOffset").unwrap_or([0.; 3]), delta));
        } else {
            let sc = j::f(item, "scale", 1.);
            ensure!(sc > 0., "expected positive limb scale");
            let seg = &mut item["segments"][i - 1];
            let d = add(j::v3(seg).context("bad segment")?, scale(delta, 1. / sc));
            ensure!(len(d) > 1e-8, "edit would collapse the segment");
            *seg = json!(d);
            let joints: Vec<_> = l
                .joints
                .iter()
                .map(|p| local(sub(*p, l.joints[0])))
                .collect();
            for shape in item
                .get_mut("shapes")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                for key in ["center", "a", "b"] {
                    if let Some(point) = shape.get_mut(key) {
                        move_control(point, &joints, i, delta)?;
                    }
                }
                for p in shape
                    .get_mut("rings")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    move_control(p, &joints, i, delta)?;
                }
            }
        }
    } else {
        let station=recipe.get("rig")["spine"].as_array().into_iter().flatten().find(|v|v["name"]==bone)
            .and_then(|v|v["station"].as_str()).context("construction needs a limb joint or explicit rig.spine station. Use pivot mode for other bones")?.to_owned();
        ensure!(delta[0] == 0., "spine stations stay on the midline");
        ensure!(
            recipe.get("body")["part"] == "spine_body",
            "edit the profile directly for a traced trunk"
        );
        let st = recipe.0["spine"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["id"] == station)
            .context("missing station")?;
        st["y"] = json!(j::f(st, "y", 0.) + delta[1]);
        st["z"] = json!(j::f(st, "z", 0.) + delta[2]);
    }
    Ok(())
}

pub fn edit(
    recipe: &Recipe,
    mode: &str,
    bone: &str,
    delta: V3,
    mirror: bool,
    out: &Path,
) -> Result<Value> {
    ensure!(
        delta.iter().all(|x| x.is_finite()) && len(delta) > 0.,
        "supply a finite, nonzero --delta x,y,z"
    );
    let original = gb_rig::assemble(recipe, &Default::default())?;
    let mut next = recipe.clone();
    let rest = |asset: &gb_rig::Asset, name: &str| -> Result<V3> {
        let b = asset
            .bone(name)
            .with_context(|| format!("unknown bone {name}"))?;
        ensure!(b.parent.is_some(), "root is reserved for game movement");
        Ok(sub(b.rest, [0., asset.ground, 0.]))
    };
    let before = rest(&original, bone)?;
    match mode {
        "construct" => {
            ensure!(
                recipe.get("rig")["pivots"]
                    .as_object()
                    .is_none_or(|p| p.is_empty()),
                "remove absolute rig.pivots before reshaping a skeleton"
            );
            construct(&mut next, &original, bone, delta, mirror)?;
        }
        "pivot" => {
            ensure!(
                next.get("rig").is_null() || next.get("rig").is_object(),
                "expected rig object"
            );
            next.0["rig"]["pivots"][bone] = json!(add(before, delta));
            if mirror {
                let other = partner(bone).context("mirror requires an _L or _R suffix")?;
                next.0["rig"]["pivots"][&other] =
                    json!(add(rest(&original, &other)?, mirrored(delta)));
            }
        }
        _ => anyhow::bail!("--mode must be construct or pivot"),
    }
    let rebuilt = gb_rig::assemble(&next, &Default::default())?;
    let unchanged = original.positions == rebuilt.positions && original.indices == rebuilt.indices;
    let after = rest(&rebuilt, bone)?;
    let anatomy = crate::anatomy::validate(&next, &rebuilt)?;
    if mode == "pivot" {
        ensure!(unchanged, "pivot changed rest geometry");
        ensure!(
            len(sub(after, add(before, delta))) < 1e-8,
            "pivot was not applied"
        );
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::File::create_new(out).context("choose a fresh output recipe")?;
    writeln!(file, "{}", crate::jsfmt::pretty(&next.0))?;
    Ok(
        json!({"anatomy":anatomy,"recipe":out,"mode":mode,"bone":bone,"before":before,"after":after,"shapePreserved":unchanged}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shaped_limb_controls_follow_the_chain() {
        let joints = [[0.; 3], [0., 1., 0.], [0., 2., 0.]];
        let mut p = json!([0, 0.5, 0, 2, 3]);
        move_control(&mut p, &joints, 1, [1., 0., 0.]).unwrap();
        assert_eq!(p, json!([0.5, 0.5, 0.0, 2, 3]));
    }
    #[test]
    fn construction_and_pivot_have_distinct_geometry_effects() -> Result<()> {
        let mut raw = crate::ops::new_recipe("test", "quadruped")?;
        raw["clay"]["voxel"] = json!(0.02);
        let recipe = Recipe::from_value(raw)?;
        let dir = std::env::temp_dir().join(format!("gb-edit-{}", std::process::id()));
        let delta = [0.02, 0., 0.01];
        let out = dir.join("constructed.json");
        assert!(edit(&recipe, "construct", "fore_lower_L", delta, false, &out).is_err());
        let v = edit(&recipe, "construct", "fore_lower_L", delta, true, &out)?;
        assert_eq!(v["shapePreserved"], false);
        let edited = Recipe::load(&out)?;
        let a = gb_rig::layout(&recipe)?;
        let b = gb_rig::layout(&edited)?;
        for name in ["fore_lower_L", "fore_lower_R", "fore_paw_L", "fore_paw_R"] {
            let pos =
                |l: &gb_rig::Layout| l.bones.iter().find(|b| b.name == name).unwrap().position;
            let d = if name.ends_with("_L") {
                delta
            } else {
                mirrored(delta)
            };
            assert!(len(sub(sub(pos(&b), pos(&a)), d)) < 1e-8);
        }
        let out = dir.join("pivot.json");
        let v = edit(&recipe, "pivot", "fore_lower_R", delta, true, &out)?;
        assert_eq!(v["shapePreserved"], true);
        let p = Recipe::load(&out)?;
        assert!(p.get("rig")["pivots"]["fore_lower_L"].is_array());
        assert!(edit(&recipe, "pivot", "fore_lower_R", delta, true, &out).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
