//! The showcase recipes pass all hard gates through the same build
//! entry point the CLI uses, and report their quality flags.
use gb_core::Recipe;
use std::path::PathBuf;

fn showcase(name: &str) -> Recipe {
    Recipe::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples").join(name).join("recipe.json")).unwrap()
}

#[test]
fn showcases_pass_hard_gates() {
    let scratch = std::env::temp_dir().join(format!("gb-gates-{}", std::process::id()));
    for (name, texture) in [("beagle", 256), ("moth", 1024), ("ray", 1024)] {
        let opts = gb_tools::BuildOptions { texture, ao_rays: 8, ..Default::default() };
        let out = scratch.join(name);
        let v = gb_tools::cmd::write_build(&showcase(name), &opts, &out, Some(name), true, false)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let report: serde_json::Value = serde_json::from_slice(
            &std::fs::read(v["report"].as_str().unwrap()).unwrap()).unwrap();
        let sidecar: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out.join(format!("{name}.asset.json"))).unwrap()).unwrap();
        assert_eq!(sidecar["material"]["textureSize"], opts.texture);
        let anatomy = &report["anatomy"];
        assert_eq!(anatomy["pass"], true, "{name}: {anatomy}");
        let checks = anatomy["checks"].as_array().unwrap();
        assert!(checks.len() >= 7 && checks.iter().all(|c| c["pass"] == true), "{name}: {checks:?}");
        let gates = report["gates"]["gates"].as_array().expect("gates");
        assert_eq!(gates.len(), 5, "{name}: expected all five hard gates");
        for gate in gates {
            assert_eq!(gate["pass"], true, "{name}: {}", serde_json::to_string_pretty(gate).unwrap());
        }
        // These three fixtures have known visible defects. Losing the warnings
        // is a regression even if the exported asset still passes every gate.
        let flags = report["flags"].as_array().expect("flags");
        assert!(flags.iter().any(|f| f["severity"] == "warning"), "{name}: missing warning, got {flags:?}");
        for f in flags {
            assert!(f["severity"] == "warning" || f["severity"] == "info", "{name}: {f}");
            assert!(f["look"].as_str().is_some_and(|s| !s.trim().is_empty()), "{name}: {f}");
        }
    }
    let _ = std::fs::remove_dir_all(scratch);
}

#[test]
fn renders_the_creature() {
    let src = gb_tools::render::Source::from_recipe(&showcase("beagle"), None, false).unwrap();
    let a = gb_tools::render::RenderArgs { width: 320, height: 200, ..Default::default() };
    let img = gb_tools::render::render_one(&src, "side", None, 0.0, &a).unwrap();
    // Clay is darker than the background/ground: a side view covers a fair share of the frame.
    let clay = img.px.iter().filter(|p| (p[0] as u32 + p[1] as u32 + p[2] as u32) < 3 * 170).count();
    let frac = clay as f64 / img.px.len() as f64;
    assert!(frac > 0.08 && frac < 0.6, "clay covers {frac} of the frame");
}

/// The range-of-motion sweep runs on every build: the surface is closed (its
/// volume is exact), every joint that moves skin is swept, rest keeps its
/// volume, and a clean joint (the beagle's elbow) stays below the flag while
/// both shoulders stay below the warning thresholds.
#[test]
fn range_of_motion_runs_on_every_build() {
    let recipe = showcase("beagle");
    let opts = gb_tools::BuildOptions { anim: false, texture: 256, ao_rays: 4, ..Default::default() };
    let res = gb_tools::build_asset(&recipe, &opts).unwrap();
    let rom = &res.report["rom"];
    assert_eq!(rom["openEdges"], 0, "the clay surface must be closed");
    let joints = rom["joints"].as_array().unwrap();
    let row = |b: &str| joints.iter().find(|j| j["bone"] == b).unwrap_or_else(|| panic!("{b} not swept"));
    for b in ["fore_upper_L", "fore_lower_L", "hind_upper_L", "neck1", "head", "tail_1"] { row(b); }
    let elbow = row("fore_lower_L");
    assert!(elbow["worst"]["loss"].as_f64().unwrap().abs() < gb_tools::gates::ROM_INFO_VOLUME, "{elbow}");
    assert!(elbow["worstFold"]["share"].as_f64().unwrap() < gb_tools::gates::ROM_INFO_FOLD, "{elbow}");
    let flags = gb_tools::gates::rom_flags(rom);
    // A narrow arm mounted outside the rib cage passed the bend tests but
    // looked bolted on. Compare the actual rest surface across both sides
    // in the beagle's chest and shoulder bands (meters in the scaled asset).
    for side in [-1.0_f32, 1.0] {
        let extent = |near: f32, far: f32| res.asset.positions.chunks_exact(3)
            .filter(|p| (0.19..0.31).contains(&p[1]) && (near..far).contains(&p[2]))
            .map(|p| side * p[0]).fold(0.0_f32, f32::max);
        let ribs = extent(-0.02, 0.02);
        let shoulder = extent(0.04, 0.12);
        assert!(ribs > 0.0 && (0.95..1.13).contains(&(shoulder / ribs)),
            "beagle side {side}: shoulder {shoulder}, ribs {ribs}");
    }
    for name in ["fore_upper_L", "fore_upper_R"] {
        let shoulder = row(name);
        assert!(shoulder["worst"]["loss"].as_f64().unwrap().abs() < gb_tools::gates::ROM_WARN_VOLUME, "{shoulder}");
        assert!(shoulder["worstFold"]["share"].as_f64().unwrap() < gb_tools::gates::ROM_WARN_FOLD, "{shoulder}");
    }
    // Side-bending a hind leg under the body runs it into the other hind leg:
    // a collision with a neighbour, told apart from the joint's own crease.
    let hip = row("hind_upper_R");
    assert!(hip["contacts"].as_array().unwrap().iter().any(|c| c["kind"] == "collision" && c["into"] == "hind_upper_L"), "{hip}");
    assert!(flags.iter().any(|f| f["bone"] == "hind_upper_R" && f["kind"] == "collision"), "{flags:?}");
}

#[test]
fn painted_weights_reach_both_sides_and_give_a_girdle_its_skin() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json");
    let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for l in value["limbs"].as_array_mut().unwrap() {
        if l["uid"] == "fore" { l["girdle"] = serde_json::json!([-0.04, 0.16, -0.10]); }
    }
    value["skin"] = serde_json::json!({"paint": [
        {"op": "set", "bone": "fore_girdle", "value": 0.6, "region": {"along": [-0.1, 1.0], "within": 0.45, "edge": 0.4}},
        {"op": "smooth", "region": {"bone": "fore_upper", "along": [-0.4, 1.1], "within": 1.5}, "iterations": 8}]});
    let recipe = gb_core::Recipe::from_value(value.clone()).unwrap();
    let opts = gb_tools::BuildOptions { anim: false, texture: 256, ao_rays: 4, ..Default::default() };
    let res = gb_tools::build_asset(&recipe, &opts).unwrap();
    let a = &res.asset;
    let strokes = res.report["paint"].as_array().expect("report.paint");
    assert!(strokes.iter().all(|s| s["vertices"].as_u64().unwrap() > 50), "{strokes:?}");
    // Each side's girdle now carries skin it had almost none of.
    for side in ["L", "R"] {
        let g = a.bone_index[&format!("fore_girdle_{side}")];
        let owned = (0..a.vertex_count()).filter(|&v| (0..4).any(|k| a.skin_index[4 * v + k] as usize == g && a.skin_weight[4 * v + k] > 0.4)).count();
        assert!(owned > 100, "fore_girdle_{side} owns {owned} vertices");
    }
    for v in 0..a.vertex_count() {
        let s: f32 = (0..4).map(|k| a.skin_weight[4 * v + k]).sum();
        assert!((s - 1.0).abs() < 1e-3, "vertex {v} sums to {s}");
    }
    // A malformed stroke is an error, never ignored.
    value["skin"] = serde_json::json!({"paint": [{"op": "set", "bone": "fore_upper", "value": 0.5, "region": {"radius": 2}}]});
    let err = gb_tools::build_asset(&gb_core::Recipe::from_value(value).unwrap(), &opts).err().expect("unknown region key");
    assert!(err.to_string().contains("unknown key radius"), "{err}");
}

#[test]
fn reference_checks_detect_the_previous_showcase_defects() {
    for (name, missing) in [
        ("beagle", &["shoulder / ribs L", "shoulder / ribs R", "front outline"][..]),
        ("moth", &["thoracic legs", "spoon spacing / span"][..]),
        ("ray", &["paired eye", "paired lobe", "pectoral roots meet the disc"][..]),
    ] {
        let mut recipe = showcase(name);
        match name {
            "beagle" => {
                recipe.0["limbs"][0]["rootOffset"] = serde_json::json!([0,0,0]);
                recipe.0["limbs"][0]["radii"][0] = serde_json::json!(0.076);
            }
            "moth" => {
                recipe.0["limbs"].as_array_mut().unwrap().truncate(3);
                recipe.0["limbs"][1]["segments"][1][0] = serde_json::json!(-0.05);
            }
            "ray" => {
                for p in recipe.0["parts"].as_array_mut().unwrap() {
                    p["mirror"] = serde_json::json!(false);
                }
                recipe.0["limbs"][0]["shapes"][0]["rings"].as_array_mut().unwrap().remove(0);
                recipe.0["limbs"][0].as_object_mut().unwrap().remove("rootReach");
                recipe.0["limbs"][0]["rootBlend"] = serde_json::json!(0.08);
            }
            _ => unreachable!(),
        }
        let asset = gb_rig::assemble(&recipe, &Default::default()).unwrap();
        let report = gb_tools::anatomy::validate(&recipe, &asset).unwrap();
        assert_eq!(report["pass"], false, "{name}");
        for &key in missing {
            assert!(report["checks"].as_array().unwrap().iter().any(|c| c["name"] == key && c["pass"] == false), "{name} missed {key}");
        }
    }
}
