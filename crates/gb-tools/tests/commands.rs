//! Recipe commands print the same JSON as the JS tools (fixtures/commands).
use gb_core::Recipe;
use gb_tools::{jsfmt::normalize, ops};
use serde_json::Value;
use std::path::PathBuf;

fn fx(name: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/commands").join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}
fn beagle() -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/beagle/recipe.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}
/// Parts added after the JS freeze are not in the fixtures.
const RS_ONLY: &[&str] = &["prims"];
fn strip_new(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().filter(|x| !x.as_str().map_or(false, |s| RS_ONLY.contains(&s))).map(strip_new).collect()),
        Value::Object(o) => Value::Object(o.into_iter().filter(|(k, _)| !RS_ONLY.contains(&k.as_str())).map(|(k, x)| (k, strip_new(x))).collect()),
        x => x,
    }
}
fn same(ours: Value, theirs: Value, what: &str) {
    let (a, b) = (normalize(strip_new(ours)), normalize(theirs));
    if a != b {
        let (sa, sb) = (serde_json::to_string_pretty(&a).unwrap(), serde_json::to_string_pretty(&b).unwrap());
        let line = sa.lines().zip(sb.lines()).position(|(x, y)| x != y).unwrap_or(0);
        panic!("{what} differs at line {line}:\n ours: {}\n js:   {}", sa.lines().nth(line).unwrap_or(""), sb.lines().nth(line).unwrap_or(""));
    }
}

#[test] fn describe_recipe() { same(ops::describe_recipe(&Recipe(beagle())).unwrap(), fx("describe_beagle.json"), "describe"); }
#[test] fn search() {
    same(ops::search_parts("paw", None, None, 15).unwrap(), fx("search_paw.json"), "search paw");
    same(ops::search_parts("drop ear", None, None, 5).unwrap(), fx("search_drop_ear.json"), "search drop ear");
}
#[test] fn describe_part() { same(ops::describe_part("paw_digitigrade").unwrap(), fx("describe_part_paw.json"), "describe part"); }
#[test] fn generators() { same(ops::generator_list(), fx("generators.json"), "generators"); }
#[test] fn surface() {
    same(ops::surface_point(&Recipe(beagle()), [0.12, 0.62, -0.2]).unwrap(), fx("surface_beagle.json"), "surface");
    same(ops::surface_point(&Recipe(beagle()), [0.0, 1.1, 0.3]).unwrap(), fx("surface_beagle_top.json"), "surface top");
}
#[test] fn apply() {
    let ops_v = fx("ops.json");
    let (r, changes) = ops::apply_ops(&beagle(), ops_v.as_array().unwrap()).unwrap();
    same(r, fx("apply_recipe.json"), "apply recipe");
    same(Value::Array(changes), fx("apply_out.json")["changes"].clone(), "apply changes");
}
#[test] fn attach() {
    let w = ops::Where { u: Some(0.4), theta: Some(90.0), depth: Some(0.9), ..Default::default() };
    let (r, change) = ops::attach_item(&beagle(), &fx("shape.json"), &w).unwrap();
    same(r, fx("attach_recipe.json"), "attach recipe");
    let mut out = fx("attach_out.json");
    out.as_object_mut().unwrap().remove("recipe");
    same(change, out, "attach change");
}
#[test] fn new_recipe() {
    same(ops::new_recipe("Fox", "quadruped").unwrap(), fx("new_recipe.json"), "new quadruped");
    same(ops::new_recipe("Creature", "blank").unwrap(), fx("new_blank.json"), "new blank");
}
