//! Game export against the JS reference: scale, sockets, collision, clip
//! metadata; LOD budgets, bake coverage and a clean validator report.
use gb_core::Recipe;
use gb_tools::{build_asset, BuildOptions};
use serde_json::Value;
use std::path::PathBuf;

/// JSON equality with numbers compared as f64 (0 == 0.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-12,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

#[test]
fn beagle_game_export() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/beagle");
    let mut recipe = Recipe::load(&dir.join("recipe.json")).unwrap();
    // Parity is against the JS engine: disable features it never had.
    recipe.0["compat"] = "globberator-3js".into();
    let js: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("game.json")).unwrap()).unwrap();
    let res = build_asset(&recipe, &BuildOptions { texture: 512, ..Default::default() }).unwrap();
    let (a, b) = (&res.sidecar, &js["sidecar"]);
    eprintln!("{}", serde_json::to_string(&res.report["game"]).unwrap());
    eprintln!("validation {}", res.report["validation"]);
    assert!(same(&a["metersPerUnit"], &b["metersPerUnit"]), "metersPerUnit: {} vs {}", a["metersPerUnit"], b["metersPerUnit"]);
    assert!(same(&a["sockets"], &b["sockets"]), "sockets: {} vs {}", a["sockets"], b["sockets"]);
    assert!(same(&a["collision"], &b["collision"]), "collision: {} vs {}", a["collision"], b["collision"]);
    assert!(same(&a["skeleton"], &b["skeleton"]), "skeleton: {} vs {}", a["skeleton"], b["skeleton"]);
    for (k, v) in b["clips"].as_object().unwrap() {
        assert!(same(&a["clips"][k]["speed"], &v["speed"]), "{k} speed");
        assert_eq!(a["clips"][k]["type"], v["type"]);
    }
    for (i, l) in a["lods"].as_array().unwrap().iter().enumerate() {
        let budget = [20000, 8000, 3000][i];
        let t = l["triangles"].as_u64().unwrap();
        assert!(t <= budget && t as f64 > budget as f64 * 0.9, "LOD{i} has {t} triangles");
    }
    let tex = &res.report["game"]["texture"];
    assert!(tex["coverage"].as_f64().unwrap() > 0.35, "atlas coverage {}", tex["coverage"]);
    assert!(tex["missRate"].as_f64().unwrap() < 0.01);
    assert_eq!(res.report["validation"]["errors"], 0, "{}", res.report["validation"]);
}
