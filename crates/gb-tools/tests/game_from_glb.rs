//! `game --glb` on a dense GLB gives the same game GLB as building the recipe,
//! and refuses inputs it cannot carry without loss.
use gb_core::Recipe;
use gb_gltf::Glb;
use gb_tools::{build_asset, from_glb::game_from_glb, BuildOptions};
use serde_json::{json, Value};
use std::path::PathBuf;

fn beagle() -> Recipe {
    Recipe::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json")).unwrap()
}

fn opts(dense: bool) -> BuildOptions {
    BuildOptions { dense, voxel: Some(0.045), texture: 256, ao_rays: 8, triangles: vec![6000, 2000], ..Default::default() }
}

/// Re-pack a GLB after editing its JSON (the binary chunk is unchanged).
fn repack(glb: &Glb, json: &Value) -> Vec<u8> {
    let mut js = serde_json::to_vec(json).unwrap();
    while js.len() % 4 != 0 { js.push(b' '); }
    let total = 12 + 8 + js.len() + 8 + glb.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&js);
    out.extend_from_slice(&(glb.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&glb.bin);
    out
}

#[test]
fn dense_glb_reproduces_the_game_glb() {
    let recipe = beagle();
    let native = build_asset(&recipe, &opts(false)).unwrap();
    let dense = build_asset(&recipe, &opts(true)).unwrap();
    let game = game_from_glb(&dense.glb, &opts(false)).unwrap();
    assert!(game.glb == native.glb, "game GLB from the dense GLB differs from the recipe build");
    assert_eq!(game.sidecar, native.sidecar);
    assert_eq!(game.textures, native.textures);

    // Exporters sort clips by name and rename the scene: the output is unchanged.
    let glb = Glb::parse(&dense.glb).unwrap();
    let mut js = glb.json.clone();
    js["animations"].as_array_mut().unwrap().sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    js["scenes"][0]["name"] = json!("Scene");
    let again = game_from_glb(&repack(&glb, &js), &opts(false)).unwrap();
    assert!(again.glb == native.glb, "clip order or scene name leaked into the game GLB");
}

#[test]
fn refuses_what_it_cannot_keep() {
    let recipe = beagle();
    let native = build_asset(&recipe, &opts(false)).unwrap();
    let err = game_from_glb(&native.glb, &opts(false)).err().expect("a game GLB is not a dense GLB").to_string();
    assert!(err.contains("LODs"), "{err}");

    let dense = build_asset(&recipe, &opts(true)).unwrap();
    let glb = Glb::parse(&dense.glb).unwrap();
    let mut js = glb.json.clone();
    js["nodes"][0]["rotation"] = json!([0.0, 0.7071068, 0.0, 0.7071068]);
    let err = game_from_glb(&repack(&glb, &js), &opts(false)).err().expect("rotated rest frame").to_string();
    assert!(err.contains("world-aligned"), "{err}");

    let mut js = glb.json.clone();
    js["scenes"][0].as_object_mut().unwrap().remove("extras");
    let err = game_from_glb(&repack(&glb, &js), &opts(false)).err().expect("no metadata").to_string();
    assert!(err.contains("extras.globberator"), "{err}");
}
