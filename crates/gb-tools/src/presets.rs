//! Editable recipe fragments. A preset is copied into the destination recipe,
//! so projects do not depend on the location of another project's files.
use crate::{animations, ops};
use anyhow::{bail, ensure, Context, Result};
use gb_core::{json as j, Recipe};
use gb_motion::anim::{AnimRig, Animator};
use serde_json::{json, Map, Value};
use std::{fs, io::Write, path::Path};

const FORMAT: &str = "globberator.preset.v1";

fn library_part(id: &str) -> Result<Value> {
    let card = ops::describe_part(id)?;
    let mount = &card["attach"];
    let pos = &mount["default_position"];
    let (kind, value) = match mount["kind"].as_str() {
        Some("limb") => {
            // The chain constructor consumes offsets and radii, not the
            // catalog's anatomical joint descriptions or the sculpt.
            let chain = &card["chain"];
            (
                "limb",
                json!({
                    "uid": id, "family": id, "role": card["motion"]["role"],
                    "segments": chain["segments"], "radii": chain["radii"],
                    "mirror": mount["symmetry"] == "pair",
                    "mount": {"u": pos["u"], "theta": pos["theta"], "depth": 1}
                }),
            )
        }
        Some("surface" | "tip") => {
            let data = gb_parts::library::load(id)?;
            let mut params = Map::new();
            for (key, range) in data["params"]
                .as_object()
                .context("missing part controls")?
            {
                // Leave sizing to the socket or span until explicitly edited.
                if key != "size" && id != "paw_digitigrade" {
                    params.insert(key.clone(), range[2].clone());
                }
            }
            if mount["kind"] == "tip" {
                ("tip", json!({"part": id, "params": params}))
            } else {
                ("part", json!({"part": id, "uid": id, "params": params}))
            }
        }
        Some("core") => ("reference", json!({})),
        _ => bail!("choose a library family, or use local-part for a recipe instance"),
    };
    let note = match kind {
        "reference" => "Core reference only. Author the body with a spine or profile.",
        "tip" => "Set --uid to the target limb. This replaces its tip in the output recipe.",
        "limb" => "Editable chain based on the family's rest offsets, radii and motion data.",
        _ if mount["host"] == "limb" => "Set value.onLimb to a target limb before applying.",
        _ => "Uses the family's default position unless you supply a mount or host.",
    };
    Ok(json!({"kind": kind, "value": value, "reference": card, "note": note}))
}

fn study(recipe: &Recipe, id: &str) -> Result<Value> {
    let entry = animations::load_catalog(&animations::library_root())?
        .into_iter()
        .find(|e| e["id"] == id)
        .context("unknown motion study")?;
    let asset = gb_rig::assemble(recipe, &Default::default())?;
    let rig = AnimRig::from_asset(&asset, recipe)?;
    let decks = animations::find_archetypes(&rig, recipe);
    let an = Animator::new(rig);
    let mut card = animations::assess(&entry, &an, &decks, recipe);
    let binding = card["clip"].clone();
    ensure!(card["status"] != "incompatible", "{id}: {}", card["reason"]);
    let arch = j::s(&entry, "archetype").context("missing deck")?;
    let name = j::s(&entry, "action").context("missing action")?;
    card["sheet"] = json!(format!("library/animations/sheets/{arch}/{name}.png"));
    let (kind, name, value, note) = match binding.as_str() {
        Some(base) if an.can_play(base) => {
            let mut style = json!({});
            for key in ["stride", "lift"] {
                if let Some(x) = entry["style"].get(key) {
                    style[key] = x.clone();
                }
            }
            // Keep the procedural base, including any name-dependent behavior.
            // The original action keys are also available for local authoring.
            if let Some(action) = gb_motion::anim::animator::actions().get(base) {
                let tracks: std::collections::BTreeMap<_, _> = action.tracks.iter().collect();
                card["actionKeys"] = json!({"length": action.length, "tracks": tracks});
            }
            (
                "clip",
                name,
                json!({"base":base, "style":style, "overlay":{}}),
                "Edit style or overlay. The base drives timing and pose.",
            )
        }
        Some(base) => (
            "include",
            base,
            json!({"clip":base}),
            "Legacy quadruped clip. Selects the native clip without renaming or overlays.",
        ),
        None => (
            "clip",
            name,
            json!({"length":entry["seconds"], "loop":entry["loop"], "tracks":{}}),
            "Reference only. Inspect the pose sheet and fill value.tracks before applying.",
        ),
    };
    Ok(json!({"kind":kind,"name":name,"value":value,"reference":card,"note":note}))
}

pub fn derive(kind: &str, id: &str, recipe: Option<&Recipe>, out: &Path) -> Result<Value> {
    let source = || recipe.context("this preset kind requires --recipe");
    let mut preset = match kind {
        "part" => library_part(id)?,
        "motion" => study(source()?, id)?,
        "local-part" | "limb" => {
            let src = source()?;
            let limb = kind == "limb";
            let items = if limb { src.limbs() } else { src.parts() };
            let value = items
                .iter()
                .find(|v| v["uid"] == id)
                .context("unknown recipe uid")?;
            json!({"kind":if limb { "limb" } else { "part" }, "value":value})
        }
        "clip" => {
            let value = source()?.get("motion")["clips"]
                .get(id)
                .context("unknown authored clip")?;
            json!({"kind":"clip","name":id,"value":value})
        }
        _ => bail!("expected part, motion, local-part, limb or clip"),
    };
    preset["format"] = json!(FORMAT);
    preset["source"] = json!({"kind":kind,"id":id});
    preset["remap"] = json!({});
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
        let canonical = if dir.as_os_str().is_empty() {
            std::env::current_dir()?
        } else {
            dir.canonicalize()?
        };
        for root in [
            gb_parts::library::root(),
            crate::library::home().join("library"),
        ] {
            if let Ok(locked) = root.canonicalize() {
                ensure!(
                    !canonical.starts_with(locked),
                    "choose a project path outside the locked library"
                );
            }
        }
    }
    let mut file = fs::File::create_new(out).with_context(|| {
        format!(
            "choose a new preset path, could not create {}",
            out.display()
        )
    })?;
    writeln!(file, "{}", crate::jsfmt::pretty(&preset))?;
    Ok(
        json!({"preset":out,"kind":preset["kind"],"value":preset["value"],"note":preset["note"],
        "status":preset["reference"]["status"],"sheet":preset["reference"]["sheet"]}),
    )
}

fn remap(target: &mut Value, names: &Value) {
    if let Some(new) = target.as_str().and_then(|s| names.get(s)) {
        *target = new.clone();
    }
}

fn remap_clip(clip: &mut Value, names: &Value) -> Result<()> {
    for path in ["/finWave/limb", "/finWave/tail"] {
        if let Some(uid) = clip.pointer_mut(path) {
            remap(uid, names);
        }
    }
    for path in ["/tracks", "/overlay", "/style/offsets"] {
        let Some(map) = clip.pointer_mut(path) else {
            continue;
        };
        let map = map
            .as_object_mut()
            .context("expected a map of animation channels")?;
        for (key, mut v) in std::mem::take(map) {
            let name = if path == "/style/offsets" {
                j::s(names, &key).unwrap_or(&key).to_string()
            } else if let Some((target, channel)) = key.rsplit_once('.') {
                let (prefix, target) = target
                    .strip_prefix("bone:")
                    .map_or(("", target), |b| ("bone:", b));
                if let Some(chain) = v.get_mut("chain").and_then(Value::as_array_mut) {
                    for child in chain {
                        remap(child, names);
                    }
                }
                format!(
                    "{prefix}{}.{channel}",
                    j::s(names, target).unwrap_or(target)
                )
            } else {
                key
            };
            ensure!(
                map.insert(name.clone(), v).is_none(),
                "duplicate target after remap: {name}"
            );
        }
    }
    Ok(())
}

fn apply_clip(
    recipe: &Recipe,
    mut value: Value,
    name: &str,
    names: &Value,
    include_only: bool,
) -> Result<Value> {
    let mut next = recipe.clone();
    let motion = &mut next.0["motion"];
    ensure!(
        motion.is_null() || motion.is_object(),
        "motion must be an object"
    );
    ensure!(
        motion["clips"].is_null() || motion["clips"].is_object(),
        "motion.clips must be an object"
    );
    if include_only {
        ensure!(
            value["clip"] == name && value.as_object().is_some_and(|o| o.len() == 1),
            "legacy motion requires its original name and no edits"
        );
        ensure!(
            motion["clips"].get(name).is_none(),
            "authored clip shadows {name}"
        );
    } else {
        remap_clip(&mut value, names)?;
        let base = value.get("base");
        let tracks = value.get("tracks");
        ensure!(
            matches!((base, tracks), (Some(Value::String(_)), None))
                || matches!((base,tracks),(None, Some(Value::Object(t))) if !t.is_empty() &&
                t.values().all(|v| v.get("keys").unwrap_or(v).as_array().is_some_and(|k|!k.is_empty()))),
            "give a base or author nonempty tracks from the pose reference"
        );
        motion["clips"][name] = value;
    }
    let asset = gb_rig::assemble(&next, &Default::default())?;
    // Exercise the actual binding against the destination, including its
    // bone names and channels, before returning a new recipe.
    gb_motion::build_clips(&asset, &next, Some(&[name.to_string()]))?;
    if next.0["motion"]["include"].is_null()
        && (include_only || matches!(name, "regrip" | "hand_feed"))
    {
        let defaults = gb_motion::build_clips(&asset, &next, None)?;
        next.0["motion"]["include"] = json!(defaults.iter().map(|c| &c.name).collect::<Vec<_>>());
    }
    if let Some(include) = next.0["motion"].get_mut("include") {
        let list = include
            .as_array_mut()
            .context("motion.include must be an array")?;
        if !list.iter().any(|v| v == name) {
            list.push(json!(name));
        }
    }
    Ok(next.0)
}

pub fn apply(recipe: &Recipe, preset: &Value, uid: Option<&str>) -> Result<Value> {
    ensure!(preset["format"] == FORMAT, "expected {FORMAT}");
    let mut value = preset["value"].clone();
    ensure!(value.is_object(), "expected an object in preset.value");
    let names = &preset["remap"];
    ensure!(
        names.is_null()
            || names.as_object().is_some_and(|o| o
                .values()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty()))),
        "remap must map names to nonempty strings"
    );
    ensure!(
        uid.is_none_or(|u| !u.trim().is_empty()),
        "empty destination uid"
    );
    match j::s(preset, "kind") {
        Some(kind @ ("clip" | "include")) => {
            let name = uid
                .or_else(|| j::s(preset, "name"))
                .filter(|n| !n.trim().is_empty())
                .context("missing clip name")?;
            apply_clip(recipe, value, name, names, kind == "include")
        }
        Some("tip") => {
            let limb = uid.context("tip needs --uid of the destination limb")?;
            let mut next = recipe.clone();
            let target = next.0["limbs"]
                .as_array_mut()
                .and_then(|limbs| limbs.iter_mut().find(|l| l["uid"] == limb))
                .context("unknown destination limb")?;
            ensure!(value["part"].is_string(), "missing tip part");
            target["tip"] = value;
            gb_rig::layout(&next)?;
            Ok(next.0)
        }
        Some(kind @ ("part" | "limb")) => {
            if kind == "limb" {
                let segs: Vec<[f64; 3]> = serde_json::from_value(value["segments"].clone())
                    .context("invalid limb segments")?;
                let radii: Vec<f64> =
                    serde_json::from_value(value["radii"].clone()).context("invalid limb radii")?;
                ensure!(!segs.is_empty() && radii.len() == segs.len()+1
                    && value.get("joints").is_none_or(|v|v.as_array().is_some_and(|a|a.len()==segs.len())),
                    "expected xyz segments, one more radius than segments and one joint name per segment");
            } else {
                ensure!(
                    value["part"].is_string() && value.get("segments").is_none(),
                    "expected a part"
                );
            }
            for path in [
                "/on",
                "/onLimb",
                "/bone",
                "/params/bone",
                "/mount/bind/0",
                "/mount/bind/1",
            ] {
                if let Some(target) = value.pointer_mut(path) {
                    remap(target, names);
                }
            }
            if let Some(mount) = value.get_mut("mount").and_then(Value::as_object_mut) {
                if let Some(pos) = mount.remove("u") {
                    ensure!(!mount.contains_key("bind"), "choose mount.u or mount.bind");
                    let u = pos
                        .as_f64()
                        .filter(|u| (0.0..=1.0).contains(u))
                        .context("mount.u must be 0..1")?;
                    mount.insert("bind".into(), ops::bind_for_u(recipe, u)?);
                }
            }
            let at = ops::Where {
                uid: uid.map(str::to_owned),
                ..Default::default()
            };
            Ok(ops::attach_item(&recipe.0, &value, &at)?.0)
        }
        Some("reference") => bail!("reference only, author the body before use"),
        _ => bail!("unknown preset kind"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(template: &str) -> Recipe {
        let mut r = ops::new_recipe("test", template).unwrap();
        r["clay"]["voxel"] = json!(0.025);
        Recipe::from_value(r).unwrap()
    }

    #[test]
    fn local_copy_is_editable_and_preserved() -> Result<()> {
        let r = recipe("quadruped");
        let dir = std::env::temp_dir().join(format!("gb-preset-{}", std::process::id()));
        let path = dir.join("nose.json");
        derive("local-part", "nose", Some(&r), &path)?;
        ensure!(
            derive("local-part", "snout", Some(&r), &path).is_err(),
            "preset overwritten"
        );
        let mut copy: Value = serde_json::from_slice(&fs::read(&path)?)?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        copy["value"]["params"]["tone"] = json!(0.25);
        copy["remap"] = json!({"head":"snout"});
        let next = apply(&r, &copy, Some("second_nose"))?;
        let item = next["parts"].as_array().unwrap().last().unwrap();
        assert_eq!(item["on"], "snout");
        assert_eq!(item["params"]["tone"], 0.25);
        assert_eq!(item["uid"], "second_nose");
        assert_eq!(r.parts().len() + 1, next["parts"].as_array().unwrap().len());
        Ok(())
    }

    #[test]
    fn library_chain_tip_and_surface_fit_their_slots() -> Result<()> {
        let mut arm = library_part("arm_grasping")?;
        arm["format"] = json!(FORMAT);
        let r = Recipe::from_value(apply(&recipe("blank"), &arm, Some("arm"))?)?;
        assert!(r.limbs()[0]["mount"]["bind"].is_array());
        let mut tip = library_part("hand_pincer")?;
        tip["format"] = json!(FORMAT);
        assert!(apply(&r, &tip, None).is_err());
        let r = Recipe::from_value(apply(&r, &tip, Some("arm"))?)?;
        assert_eq!(r.limbs()[0]["tip"]["part"], "hand_pincer");
        let mut ear = library_part("ear_pinna")?;
        ear["format"] = json!(FORMAT);
        let next = apply(&r, &ear, Some("ear"))?;
        assert_eq!(next["parts"][0]["uid"], "ear");
        Ok(())
    }

    #[test]
    fn studies_distinguish_motion_and_reference() -> Result<()> {
        let r = recipe("quadruped");
        let mut walk = study(&r, "pawed_quadruped.walk")?;
        walk["format"] = json!(FORMAT);
        assert_eq!(walk["value"]["base"], "walk");
        let next = apply(&r, &walk, Some("amble"))?;
        assert_eq!(
            next["motion"]["include"]
                .as_array()
                .unwrap()
                .last()
                .unwrap(),
            "amble"
        );
        let mut prowl = study(&r, "pawed_quadruped.prowl")?;
        prowl["format"] = json!(FORMAT);
        assert_eq!(prowl["reference"]["status"], "reference_only");
        assert!(apply(&r, &prowl, None).is_err());
        prowl["value"]["tracks"] = json!({"body_roll":[[0,0],[0.3,8]]});
        let next = apply(&r, &prowl, None)?;
        assert!(next["motion"]["clips"]["prowl"]["tracks"].is_object());
        Ok(())
    }

    #[test]
    fn clip_remapping_preserves_channels_and_detects_collisions() -> Result<()> {
        let mut clip = json!({"style":{"offsets":{"leg":0.3}},
            "overlay":{"leg.swivel":[],"bone:shoulder.rotation":{"chain":["elbow"]}}});
        remap_clip(&mut clip, &json!({"leg":"fore","shoulder":"a","elbow":"b"}))?;
        assert_eq!(clip["style"]["offsets"]["fore"], 0.3);
        assert_eq!(clip["overlay"]["bone:a.rotation"]["chain"], json!(["b"]));
        clip["overlay"]["hind.swivel"] = json!([]);
        assert!(remap_clip(&mut clip, &json!({"hind":"fore"})).is_err());
        Ok(())
    }
}
