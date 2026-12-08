//! The five hard gates pass on the reference beagle, and the renderer draws it.
use gb_core::Recipe;
use std::path::PathBuf;

fn beagle() -> Recipe { Recipe::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/beagle/recipe.json")).unwrap() }

#[test]
fn beagle_passes_hard_gates() {
    let out = std::env::temp_dir().join(format!("gb-gates-{}", std::process::id()));
    let opts = gb_tools::BuildOptions { texture: 256, ao_rays: 8, ..Default::default() };
    let v = gb_tools::cmd::write_build(&beagle(), &opts, &out, None, true, false).unwrap();
    let report: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(v["report"].as_str().unwrap()).unwrap()).unwrap();
    for g in report["gates"]["gates"].as_array().unwrap() {
        assert_eq!(g["pass"], true, "gate failed: {}", serde_json::to_string_pretty(g).unwrap());
    }
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn renders_the_creature() {
    let src = gb_tools::render::Source::from_recipe(&beagle(), None, false).unwrap();
    let a = gb_tools::render::RenderArgs { width: 320, height: 200, ..Default::default() };
    let img = gb_tools::render::render_one(&src, "side", None, 0.0, &a).unwrap();
    // Clay is darker than the background/ground: a side view covers a fair share of the frame.
    let clay = img.px.iter().filter(|p| (p[0] as u32 + p[1] as u32 + p[2] as u32) < 3 * 170).count();
    let frac = clay as f64 / img.px.len() as f64;
    assert!(frac > 0.08 && frac < 0.6, "clay covers {frac} of the frame");
}
