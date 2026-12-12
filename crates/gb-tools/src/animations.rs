//! The creature motion library: 348 studies across 15 body plans in
//! library/animations/decks. `list` infers which decks fit a rig and marks
//! each entry ready, reference_only, unavailable or incompatible; `bake`
//! builds a GLB with the selected entries' native clips and checks it.
use crate::{cmd::write_build, BuildOptions};
use anyhow::{anyhow, bail, Result};
use gb_core::{json as j, Recipe};
use gb_motion::anim::{AnimRig, Animator};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ARCHETYPES: [&str; 15] = ["biped", "hoofed_quadruped", "pawed_quadruped", "hopper", "hexapod", "bird", "bat", "flying_insect",
    "glider", "climber", "fish", "cetacean", "paddler", "serpentine", "radial"];
const CATEGORIES: [&str; 6] = ["locomotion", "transition", "idle", "feeding", "combat", "reaction"];
const PATTERNS: [&str; 27] = ["walk", "trot", "run", "gallop", "hop", "crawl", "climb", "fly", "glide", "swim", "paddle", "undulate", "pulse",
    "idle", "look", "rest", "feed", "drink", "display", "attack", "dodge", "hit", "fall", "rise", "turn", "stop", "takeoff"];
const PATTERNS_MORE: [&str; 2] = ["land", "dive"];
const STYLE_KEYS: [&str; 5] = ["stride", "lift", "pitch", "tilt", "reach"];

/// Entries the Python runtime left unbound that the Rust engines can play:
/// directional variants of the animator, and the quadruped trot and gallop.
const RUST_BINDINGS: [(&str, &str); 12] = [
    ("biped.backpedal", "walk_back"), ("biped.sidestep", "walk_left"), ("biped.sprint", "run"),
    ("hoofed_quadruped.backstep", "walk_back"), ("pawed_quadruped.backward_walk", "walk_back"), ("hexapod.reverse_crawl", "walk_back"),
    ("hoofed_quadruped.trot", "trot"), ("hoofed_quadruped.canter", "gallop"), ("pawed_quadruped.canter", "gallop"),
    ("pawed_quadruped.gallop", "gallop"), ("hoofed_quadruped.gallop", "gallop"), ("hoofed_quadruped.planted_turn", "turn_left_90"),
];

pub fn library_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library/animations") }

fn slug(s: &str) -> bool {
    let mut parts = s.split('_');
    let first = parts.next().unwrap_or("");
    first.chars().next().map_or(false, |c| c.is_ascii_lowercase()) && first.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

/// Read and validate every deck; entries sorted by body plan then action.
pub fn load_catalog(root: &Path) -> Result<Vec<Value>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root.join("decks"))?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map_or(false, |x| x == "json")).collect();
    paths.sort();
    if paths.is_empty() { bail!("no animation decks in {}", root.join("decks").display()); }
    let mut entries: Vec<Value> = vec![];
    for path in paths {
        let deck: Value = serde_json::from_str(&std::fs::read_to_string(&path)?).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        let items = deck.as_array().ok_or_else(|| anyhow!("{}: expected an array of entries", path.display()))?;
        for (i, item) in items.iter().enumerate() {
            let (arch, action) = (j::s(item, "archetype").unwrap_or(""), j::s(item, "action").unwrap_or(""));
            if !ARCHETYPES.contains(&arch) || !slug(action) { bail!("{} entry {}: invalid archetype or action", path.display(), i + 1); }
            let key = format!("{arch}.{action}");
            if entries.iter().any(|e| e["id"] == json!(key)) { bail!("duplicate animation ID {key}"); }
            let pattern = j::s(item, "pattern").unwrap_or("");
            if !CATEGORIES.contains(&j::s(item, "category").unwrap_or("")) || !(PATTERNS.contains(&pattern) || PATTERNS_MORE.contains(&pattern)) { bail!("{key}: invalid category or pattern"); }
            for f in ["title", "notes"] { if j::s(item, f).map_or(true, |s| s.trim().is_empty()) { bail!("{key}: {f} must contain text"); } }
            let secs = item["seconds"].as_f64().unwrap_or(0.0);
            if !(0.1..=60.0).contains(&secs) { bail!("{key}: seconds must be between 0.1 and 60"); }
            if !item["loop"].is_boolean() { bail!("{key}: loop must be true or false"); }
            if let Some(ph) = item.get("phases") { if ph.as_array().map_or(true, |a| a.len() != 8) { bail!("{key}: phases must contain eight pose labels"); } }
            if let Some(st) = item.get("style").and_then(Value::as_object) {
                for (k, v) in st { if !STYLE_KEYS.contains(&k.as_str()) || !(0.0..=2.0).contains(&v.as_f64().unwrap_or(-1.0)) { bail!("{key}: style must contain known controls from 0 to 2"); } }
            }
            if item.get("source").is_some() { bail!("{key}: external media sources are not accepted; describe the motion in notes"); }
            let mut e = item.clone();
            e["id"] = json!(key);
            entries.push(e);
        }
    }
    entries.sort_by_key(|e| (ARCHETYPES.iter().position(|a| e["archetype"] == json!(a)).unwrap_or(99), j::s(e, "action").unwrap_or("").to_string()));
    Ok(entries)
}

/// Plausible decks from the rig's anatomy and motion profile (find_archetypes).
pub fn find_archetypes(rig: &AnimRig, recipe: &Recipe) -> Vec<String> {
    let legs: Vec<&gb_motion::anim::rig::LimbInfo> = rig.limbs.iter().filter(|l| l.role == "leg").collect();
    let tip_of = |uid: &str| recipe.limbs().iter().find(|l| j::s(l, "uid") == Some(uid)).and_then(|l| l.get("tip")).and_then(|t| j::s(t, "part")).unwrap_or("").to_string();
    let tips: Vec<String> = legs.iter().map(|l| tip_of(&l.uid)).collect();
    let all_tips: Vec<String> = rig.limbs.iter().map(|l| tip_of(&l.uid)).collect();
    let families: Vec<String> = rig.limbs.iter().filter_map(|l| l.family.clone()).collect();
    let names: Vec<String> = recipe.parts().iter().flat_map(|p| [j::s(p, "part").unwrap_or("").to_string(), j::s(p, "uid").unwrap_or("").to_string()]).collect();
    let has = |needle: &str| families.iter().chain(&names).any(|x| x.contains(needle));
    let profile = rig.locomotion.as_deref();
    let wings = rig.limbs.iter().any(|l| l.role == "wing") || rig.parts.iter().any(|p| p.cap == "flap");
    let mut decks: Vec<&str> = vec![];
    match legs.len() {
        1 => decks.push("hopper"),
        2 if !wings || rig.gait_humanoid => decks.push("biped"),
        4 if tips.iter().all(|t| t == "hoof" || t == "foot_hoof") => decks.push("hoofed_quadruped"),
        4 if tips.iter().all(|t| matches!(t.as_str(), "foot_paw" | "paw_padded" | "paw_digitigrade" | "pad")) => decks.push("pawed_quadruped"),
        6 => decks.push("hexapod"),
        _ => {}
    }
    if names.iter().any(|n| n == "multianchor_glide_membrane") || wings { decks.push("glider"); }
    if wings {
        if families.iter().any(|f| f.contains("bat_")) || has("bat_tail_membrane") { decks.push("bat"); }
        else if legs.len() >= 6 || has("insect") || has("elytron") { decks.push("flying_insect"); }
        // Feathered parts, or two legs on bird feet.
        else if has("feather") || has("avian") || (legs.len() == 2 && tips.iter().all(|t| t == "bird_foot")) { decks.push("bird"); }
    }
    if legs.len() >= 2 && (all_tips.iter().any(|t| t == "foot_grasping" || t == "hand_basic") || families.iter().any(|f| f == "arm_grasping")) { decks.push("climber"); }
    if profile == Some("axial_vertical") || has("flukes_cetacean") { decks.push("cetacean"); }
    let fins = rig.limbs.iter().any(|l| l.role == "fin") || rig.parts.iter().any(|p| p.cap == "paddle") || names.iter().any(|n| n.contains("fin") || n.contains("caudal") || n.starts_with("pec"));
    if (profile == Some("axial_lateral") && fins) || has("fish_") { decks.push("fish"); }
    if profile == Some("paddling") || rig.limbs.iter().any(|l| l.motion_cap.as_deref() == Some("paddle")) { decks.push("paddler"); }
    if names.iter().any(|n| n == "bell_radial") || rig.bell_center.is_some() { decks.push("radial"); }
    else if legs.is_empty() && !wings && !fins && !matches!(profile, Some("axial_vertical" | "paddling"))
        && (profile == Some("axial_lateral") || rig.body_len > 4.0 * rig.body_h.max(rig.body_w)) { decks.push("serpentine"); }
    let mut out: Vec<String> = decks.into_iter().map(String::from).collect();
    out.sort();
    out.dedup();
    out
}

/// The clip an entry binds to: the deck's native clip, or a Rust-only binding.
fn binding(entry: &Value) -> Option<(String, &'static str)> {
    let id = j::s(entry, "id").unwrap_or("");
    if let Some((_, c)) = RUST_BINDINGS.iter().find(|b| b.0 == id) { return Some((c.to_string(), "rust")); }
    j::s(entry, "native_clip").map(|c| (c.to_string(), "native"))
}

fn quadruped(recipe: &Recipe) -> bool {
    let roles: Vec<&str> = recipe.limbs().iter().filter_map(|l| j::s(l, "role")).collect();
    roles.contains(&"foreleg") && roles.contains(&"hindleg")
}

/// Status and reason for one entry on this rig.
pub fn assess(entry: &Value, an: &Animator, archetypes: &[String], recipe: &Recipe) -> Value {
    let arch = j::s(entry, "archetype").unwrap_or("");
    let b = binding(entry);
    let (status, reason) = if !archetypes.iter().any(|a| a == arch) {
        ("incompatible", format!("Rig does not match the {arch} deck"))
    } else if b.is_none() {
        ("reference_only", "This sheet has no native binding; use it as a pose reference for build-local motion".to_string())
    } else {
        let clip = b.as_ref().unwrap().0.as_str();
        let rig = &an.rig;
        let legacy = matches!(clip, "trot" | "gallop") && quadruped(recipe);
        if clip == "crawl" && rig.locomotion.as_deref() != Some("crawl") {
            ("incompatible", "Set motion.locomotion to crawl to enable this clip".into())
        } else if j::s(entry, "id") == Some("cetacean.flipper_bank_left") && !(rig.parts.iter().any(|p| p.cap == "paddle") || rig.limbs.iter().any(gb_motion::anim::animator::paddles)) {
            ("incompatible", "Flipper banking requires a paddle part or limb".into())
        } else if !(an.can_play(clip) || legacy) || (matches!(clip, "walk" | "run" | "hop") && an.legs.is_empty()) {
            ("incompatible", format!("The rig cannot perform the {clip:?} clip"))
        } else if matches!(clip, "roar" | "bite") && !rig.parts.iter().any(|p| p.cap == "mouth" && !p.jaws.is_empty()) {
            ("incompatible", "The creature needs an articulated mouth".into())
        } else if clip == "wave" && an.arms.is_empty() {
            ("incompatible", "The creature needs an articulated arm".into())
        } else {
            ("ready", "The clip is supported by this rig".into())
        }
    };
    let mut e = entry.clone();
    e["status"] = json!(status);
    e["reason"] = json!(reason);
    if let Some((clip, src)) = b { e["clip"] = json!(clip); e["binding"] = json!(src); }
    e
}

fn rig_of(recipe: &Recipe) -> Result<(AnimRig, Animator)> {
    let asset = gb_rig::assemble(recipe, &Default::default())?;
    let rig = AnimRig::from_asset(&asset, recipe)?;
    Ok((rig.clone(), Animator::new(rig)))
}

/// `animations list RECIPE [--type T]`.
pub fn list(recipe: &Recipe, archetype: Option<&str>) -> Result<Value> {
    let catalog = load_catalog(&library_root())?;
    let (rig, an) = rig_of(recipe)?;
    let archetypes = find_archetypes(&rig, recipe);
    if let Some(a) = archetype { if !ARCHETYPES.contains(&a) { bail!("unknown creature type {a:?}; available: {}", ARCHETYPES.join(", ")); } }
    let shown: Vec<String> = match archetype { Some(a) => vec![a.to_string()], None => archetypes.clone() };
    let entries: Vec<Value> = catalog.iter().filter(|e| shown.iter().any(|s| e["archetype"] == json!(s))).map(|e| {
        let a = assess(e, &an, &archetypes, recipe);
        json!({"id": a["id"], "title": a["title"], "category": a["category"], "pattern": a["pattern"], "loop": a["loop"], "seconds": a["seconds"],
               "status": a["status"], "reason": a["reason"], "clip": a.get("clip").cloned().unwrap_or(Value::Null), "binding": a.get("binding").cloned().unwrap_or(Value::Null),
               "sheet": format!("library/animations/sheets/{}/{}.png", a["archetype"].as_str().unwrap_or(""), a["action"].as_str().unwrap_or(""))})
    }).collect();
    let ready = entries.iter().filter(|e| e["status"] == "ready").count();
    let mut out = json!({"archetypes": archetypes, "native_clips": an.clips, "ready": ready, "entries": entries,
        "note": "ready: a clip binds to the study and this rig plays it (binding native from the decks, rust from the Rust engines); reference_only: a pose sheet to author a clip from (describe --motion RECIPE, authoring); incompatible: see reason. Look at a study's sheet before you use it, and at the baked strips after. animations bake RECIPE --entry ID --out DIR bakes the selected ready clips and gate-checks the GLB."});
    if shown.is_empty() { out["message"] = json!("No body plan matched this rig's anatomy. Use --type TYPE to inspect a deck and see compatibility reasons."); }
    Ok(out)
}

/// `animations bake RECIPE --entry ID... --out DIR`: bake the selected entries'
/// clips (each once), build and check the GLB, and write a report.
pub fn bake(recipe: &Recipe, entry_ids: &[String], out: &Path) -> Result<Value> {
    if entry_ids.is_empty() { bail!("select at least one animation entry with --entry ID"); }
    let catalog = load_catalog(&library_root())?;
    let (rig, an) = rig_of(recipe)?;
    let archetypes = find_archetypes(&rig, recipe);
    let mut problems = vec![];
    let mut selections = vec![];
    for (i, id) in entry_ids.iter().enumerate() {
        if entry_ids[..i].contains(id) { problems.push(format!("{id}: selected more than once")); continue; }
        match catalog.iter().find(|e| e["id"] == json!(id)) {
            None => problems.push(format!("{id}: unknown animation entry")),
            Some(e) => { let a = assess(e, &an, &archetypes, recipe); if a["status"] == "ready" { selections.push(a); } else { problems.push(format!("{id}: {}", a["reason"].as_str().unwrap_or(""))); } }
        }
    }
    if !problems.is_empty() { bail!("animation selection failed:\n{}", problems.join("\n")); }
    let mut clips: Vec<String> = vec![];
    for s in &selections { let c = s["clip"].as_str().unwrap().to_string(); if !clips.contains(&c) { clips.push(c); } }
    let opts = BuildOptions { clips: Some(clips.clone()), ..Default::default() };
    let name = format!("{}.animated", crate::cmd::base_name(recipe));
    // The gates expect exactly the selected clips.
    let mut selected = recipe.clone();
    selected.0["expectations"] = json!({"clips": clips});
    let summary = write_build(&selected, &opts, out, Some(&name), true, false)?;
    let report = json!({
        "archetypes": archetypes, "entries": selections.iter().map(|s| json!({"id": s["id"], "clip": s["clip"], "binding": s["binding"], "title": s["title"]})).collect::<Vec<_>>(),
        "clips": clips, "motion_source": "Rust animator and quadruped engine", "build": summary,
    });
    std::fs::write(out.join(format!("{name}.animation-report.json")), crate::jsfmt::pretty(&report) + "\n")?;
    Ok(report)
}
