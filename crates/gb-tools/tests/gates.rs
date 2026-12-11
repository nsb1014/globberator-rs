//! The unchanged showcase recipes pass the working-file gates (1-5) through
//! the same build entry point the CLI uses. The showcases are not finished
//! assets: gates 6 and 7 (clipping, rest pose) may fail on them, so they are
//! only checked to run and report.
use gb_core::Recipe;
use std::path::PathBuf;

fn showcase(name: &str) -> Recipe {
    Recipe::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples").join(name).join("recipe.json")).unwrap()
}

#[test]
fn showcases_pass_working_file_gates() {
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
        let gates = report["gates"]["gates"].as_array().unwrap();
        assert_eq!(gates.len(), 7, "{name}: seven gates");
        for gate in &gates[..5] {
            assert_eq!(gate["pass"], true, "{name}: {}", serde_json::to_string_pretty(gate).unwrap());
        }
        for gate in &gates[5..] { assert!(gate["pass"].is_boolean() && gate["detail"].is_object(), "{name}: {gate}"); }
        assert!(report["flags"].is_array(), "{name}: flags");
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
