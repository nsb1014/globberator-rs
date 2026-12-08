//! Parity against the JS reference (fixtures exported by globberator-3js
//! tools/export-fixtures.js). Tolerances from docs/rust-plan.md.
use gb_core::Recipe;
use gb_rig::{assemble, AssembleOptions};
use serde_json::Value;
use std::path::PathBuf;

fn fixture(name: &str) -> (Recipe, Value) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
    let mut recipe = Recipe::load(&dir.join("recipe.json")).unwrap();
    // Parity is against the JS engine: disable features it never had.
    recipe.0["compat"] = "globberator-3js".into();
    let f = std::fs::File::open(dir.join("rest.json.gz")).unwrap();
    let rest: Value = serde_json::from_reader(flate2::read::GzDecoder::new(f)).unwrap();
    (recipe, rest)
}

fn nums(v: &Value) -> Vec<f64> { v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect() }

/// Nearest-point distances between point sets via a uniform hash grid.
fn max_nearest(a: &[f64], b: &[f64], cell: f64) -> (f64, f64) {
    use std::collections::HashMap;
    let key = |p: &[f64]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64, (p[2] / cell).floor() as i64);
    let mut h: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in b.chunks_exact(3).enumerate() { h.entry(key(p)).or_default().push(i); }
    let (mut worst, mut sum) = (0f64, 0f64);
    let n = a.len() / 3;
    for p in a.chunks_exact(3) {
        let (kx, ky, kz) = key(p);
        let mut best = f64::INFINITY;
        for dx in -1..=1 { for dy in -1..=1 { for dz in -1..=1 {
            if let Some(v) = h.get(&(kx + dx, ky + dy, kz + dz)) {
                for &i in v {
                    let q = &b[3 * i..3 * i + 3];
                    best = best.min(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt());
                }
            }
        } } }
        worst = worst.max(best);
        sum += best.min(cell);
    }
    (worst, sum / n as f64)
}

fn check(name: &str) {
    let (recipe, rest) = fixture(name);
    let asset = assemble(&recipe, &AssembleOptions::default()).unwrap();
    // Bones: same names, order, parents and rest positions.
    let bones = rest["bones"].as_array().unwrap();
    assert_eq!(bones.len(), asset.bones.len(), "bone count");
    for (b, r) in asset.bones.iter().zip(bones) {
        assert_eq!(b.name, r["name"].as_str().unwrap());
        let parent = b.parent.map(|i| asset.bones[i].name.clone());
        assert_eq!(parent.as_deref(), r["parent"].as_str(), "parent of {}", b.name);
        let p = nums(&r["position"]);
        for k in 0..3 { assert!((b.rest[k] - p[k]).abs() < 1e-5, "bone {} {:?} vs {:?}", b.name, b.rest, p); }
    }
    // Contacts.
    let contacts = rest["contacts"].as_object().unwrap();
    assert_eq!(contacts.len(), asset.contacts.len());
    for (k, p) in &asset.contacts {
        let q = nums(&contacts[k]);
        for i in 0..3 { assert!((p[i] - q[i]).abs() < 1e-4, "contact {k}"); }
    }
    // Surface: two-sided nearest distance within half a voxel.
    let voxel = rest["report"]["voxel"].as_f64().unwrap();
    let ours: Vec<f64> = asset.positions.iter().map(|&v| v as f64).collect();
    let theirs = nums(&rest["positions"]);
    let (fw, fm) = max_nearest(&ours, &theirs, voxel);
    let (bw, bm) = max_nearest(&theirs, &ours, voxel);
    eprintln!("{name}: verts {} vs {}, hausdorff {fw:.2e}/{bw:.2e}, mean {fm:.2e}/{bm:.2e}", ours.len() / 3, theirs.len() / 3);
    assert!(fw.max(bw) <= voxel * 0.5, "surface differs by {} (> half voxel)", fw.max(bw));
    // Volume within 1%.
    let ti: Vec<u32> = rest["indices"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
    let tp: Vec<f32> = theirs.iter().map(|&v| v as f32).collect();
    let (va, vb) = (gb_clay::signed_volume(&asset.positions, &asset.indices), gb_clay::signed_volume(&tp, &ti));
    assert!(((va - vb) / vb).abs() < 0.01, "volume {va} vs {vb}");
    // Skin weights on matching vertices: compare dominant bone where vertex counts match.
    if ours.len() == theirs.len() {
        let si = nums(&rest["skinIndex"]);
        let mut diff = 0;
        for v in 0..asset.vertex_count() { if asset.skin_index[4 * v] as f64 != si[4 * v] { diff += 1; } }
        eprintln!("{name}: dominant-bone mismatches {diff}");
        assert!((diff as f64) < 0.001 * asset.vertex_count() as f64);
    }
}

#[test] fn beagle_rest_parity() { check("beagle"); }
#[test] fn template_rest_parity() { check("template"); }
