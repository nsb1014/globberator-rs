//! Recipe tools for the agent loop. Pure and deterministic: JSON in, JSON out.
use crate::jsfmt::to_precision;
use crate::library::load_specs;
use anyhow::{anyhow, bail, Result};
use gb_core::{json as j, math::*, Recipe, Spine};
use gb_parts::{BODY_IDS, LIMB_IDS, PART_IDS, TIP_IDS};
use gb_rig::layout;
use serde_json::{json, Map, Value};

// Status means "usable in the card's advertised recipe slot", not merely
// "has evaluable geometry". The 19 core/limb sculpts aren't body/chain constructors.
fn catalog_generator(spec: &Value) -> &'static str {
    let id = j::s(spec, "id").unwrap_or("");
    match j::s(&spec["attach"], "kind") {
        Some("surface" | "tip") if gb_parts::library::exists(id) => "implemented",
        Some("core") if BODY_IDS.contains(&id) => "implemented",
        Some("limb") if LIMB_IDS.contains(&id) => "implemented",
        _ => "pending",
    }
}

fn sorted(ids: &[&str]) -> Vec<String> { let mut v: Vec<String> = ids.iter().map(|s| s.to_string()).collect(); v.sort(); v }

pub fn generator_list() -> Value {
    json!({"body": sorted(BODY_IDS), "limb": sorted(LIMB_IDS), "tip": sorted(TIP_IDS), "part": sorted(PART_IDS)})
}

fn words(v: &Value) -> Vec<String> {
    let s = match v { Value::String(s) => s.clone(), Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(","), Value::Null => String::new(), other => other.to_string() };
    s.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// JS String.localeCompare for ASCII ids (case-insensitive first, then case).
fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

pub fn search_parts(term: &str, category: Option<&str>, host: Option<&str>, limit: usize) -> Result<Value> {
    let specs = load_specs()?;
    let q = words(&json!(term));
    let mut hits: Vec<(f64, String, Value)> = vec![];
    for s in &specs {
        if category.is_some() && j::s(s, "category") != category { continue; }
        let attach = s.get("attach").cloned().unwrap_or(Value::Null);
        if host.is_some() && j::s(&attach, "host") != host { continue; }
        let fields = [
            (words(&s["id"]), 5.0), (words(&s["search_terms"]), 4.0), (words(&s["summary"]), 2.0), (words(&s["function"]), 2.0),
            (words(&s["category"]), 1.0), (words(&s["capability"]), 2.0), (words(&attach["host"]), 1.0), (words(&s["purpose"]), 1.0),
        ];
        let mut score = 0.0;
        for w in &q {
            for (ws, weight) in &fields {
                if ws.contains(w) { score += weight; }
                else if ws.iter().any(|x| x.starts_with(w.as_str()) || (w.len() > 3 && x.contains(w.as_str()))) { score += weight / 2.0; }
            }
        }
        if q.is_empty() || score > 0.0 {
            let id = j::s(s, "id").unwrap_or("").to_string();
            let att = match (j::s(&attach, "kind"), attach.get("host")) {
                (Some(k), Some(h)) if !k.is_empty() => json!(format!("{k} on {}", h.as_str().map(String::from).unwrap_or_else(|| h.to_string()))),
                _ => Value::Null,
            };
            hits.push((score, id.clone(), json!({
                "id": id, "score": score, "summary": s.get("summary").cloned().unwrap_or(Value::Null), "category": s.get("category").cloned().unwrap_or(Value::Null),
                "function": s.get("function").cloned().unwrap_or(Value::Null), "attach": att,
                "generator": catalog_generator(s),
            })));
        }
    }
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then_with(|| locale_cmp(&a.1, &b.1)));
    let count = hits.len();
    Ok(json!({"term": term, "count": count, "results": hits.into_iter().take(limit).map(|h| h.2).collect::<Vec<_>>()}))
}

/// Cards for the built-in generators, which are not in the part library.
fn generator_card(id: &str) -> Option<Value> {
    let placement = json!({
        "on": "a host part uid (offset direction is the normal), else the spine",
        "mount": "on the spine: {bind: [station, station, t], theta, depth}",
        "onLimb, at, theta": "on a limb: at 0..1 along the chain, theta around it",
        "mirror": "true makes a pair from a spine-mounted part (parts on a host part mirror by default)",
    });
    let rotation = "pitch, yaw, roll in degrees, applied roll first, then pitch, then yaw. Positive pitch tips the forward (+z) end up; positive yaw turns forward toward outward (+x); positive roll tips the top (+y) inward.";
    Some(match id {
        "prims" => json!({
            "id": "prims", "generator": "built-in",
            "summary": "A part built from shapes listed in the recipe, with an optional bone chain: any feature the library lacks (horns, crests, upright ears, antennae, fins, spikes).",
            "frame": "Part frame at the mount: x outward (for the left instance; mirrored for the right), y up, z forward. All coordinates are creature units in this frame.",
            "placement": placement,
            "params": {
                "offset": "[x, y, z]: moves the part frame from the mount",
                "pitch, yaw, roll": rotation,
                "blend": "smooth-union radius with the host (default 0.03); larger merges more",
                "tone": "albedo 0..1 (0.55 is default clay; low is dark)",
                "tag": "label for the shapes (default the uid)",
                "chain": "[[x, y, z], ...] joints, two or more: bones uid, uid_1, ..., uid_end, parented to the host bone. Shapes without `bone` are weighted smoothly along it",
                "shapes": "the shape list (below); at least one",
                "dynamics": "spring chain on the bones: freq, damping, inertia, drag, stiffen, maxDeg, gravity",
                "contacts": "{name: [x, y, z]}: ground contact points",
                "cap": "motion capability: look, flop, flap, sway, paddle",
                "rootReach, pivot (on the part, beside params)": "as on a limb (describe --part chain): how far along its first bone the part blends into its host, and \"mount\" to keep its root joint where authored",
                "size": "uniform scale (or `span` on the part: greatest span as a multiple of the host's thickness)",
            },
            "shapes": {
                "ellipsoid": "center [x,y,z], radii [rx,ry,rz], optional pitch/yaw/roll (same convention)",
                "cone": "a [x,y,z], b [x,y,z], r [r_a, r_b]: a rounded cone from a to b",
                "loft": "rings [[x, y, z, width, thickness], ...] (two or more), width along `across` (default [1,0,0])",
                "every shape": "optional blend, tone, subtract (true cuts it away), bone (index into chain: binds rigidly to that bone)",
            },
            "errors": "Unknown keys and malformed vectors are errors, never ignored.",
            "check": "render RECIPE --views part:UID frames the part; diagnostics.partFits reports its size and seat; restFusion flags it if it lies on its host beyond its root.",
            "source": "crates/gb-parts/src/prims.rs",
        }),
        "blob" => json!({"id": "blob", "generator": "built-in", "summary": "One ellipsoid at a mount or on a host part (blockout volume).",
            "frame": "x outward, y up, z forward at the mount", "placement": placement,
            "params": {"offset": "[x,y,z]", "radii": "[rx, ry, rz]", "pitch, yaw": rotation, "blend": "default 0.04", "tone": "albedo 0..1", "tag": "label", "bone": "bone to bind to (default the host)"},
            "source": "crates/gb-parts/src/blob.rs"}),
        "profile_head" => json!({"id": "profile_head", "generator": "built-in", "summary": "A head traced from side-view contours and a breadth function, with eyes and nose inset.",
            "params": {"trace": "contours in trace units (image x rearward, y downward); trace.scale pixels make one creature unit; trace.origin lands on the mount",
                "sections, roundness, crease, bumps": "breadth along the profile", "features": "eyes and nose", "size": "uniform scale", "pitch": "degrees", "blend": "default 0.03"},
            "placement": placement, "source": "crates/gb-parts/src/head.rs"}),
        "drop_ear" => json!({"id": "drop_ear", "generator": "built-in", "summary": "A pendant ear: a thin folded flap hung from a pivot on a profile_head.",
            "params": {"levels": "[y, frontX, rearX, distanceFromMidline, thickness] in the host head's trace space", "extraLevels": "more y levels", "pivot": "root bone position", "rest": "rest pose",
                "clearance": "gap kept from the head (default 0.006; false to skip)", "foldScale, trailingCurl, billowScale": "fold shape multipliers", "tone": "albedo"},
            "placement": {"on": "the profile_head uid"}, "source": "crates/gb-parts/src/ear.rs"}),
        "chain" => json!({"id": "chain", "generator": "built-in", "summary": "A jointed limb (leg, arm, wing, fin, tail): one bone and one rounded cone per segment, plus a terminal bone and optional tip.",
            "frame": "limb frame at the mount: x outward (mirrored for the right side), y up, z forward",
            "params": {
                "uid, role": "the limb's id and what it does (foreleg, hindleg, arm, wing, fin, tail ...)",
                "mount": "{bind: [station, station, t], theta, depth} on the spine",
                "rootOffset": "Optional [x,y,z] in recipe units from the mount, X outward. Moves the whole limb, tip and attachments.",
                "segments": "[[x, y, z], ...] joint-to-joint offsets in the limb frame", "joints": "segment names", "terminal": "end bone name",
                "radii": "radius at each joint", "scale": "uniform scale", "blend": "blend between segments (default 0)",
                "rootBlend": "blend radius where the limb meets the body (units, default 0.05)",
                "surface": "joined (root blend), continuous (full host blend), or independent (separate shell with its own weights). On a limb or part beside uid. See describe --skin.",
                "rootReach": "how far along the first bone the limb blends into the body, in its lengths (default 1/3). Widen it where the upper limb is enclosed in the body (a quadruped's upper arm and thigh, a bird's thigh, a flipper to the wrist); past it the limb keeps a two-voxel seam from the body",
                "girdle": "[x, y, z]: adds a bone inside the body (a shoulder blade) from this offset of the mount down to the limb's root joint. It carries the root joint and the skin over it, and swings fore and aft with the limb. Give it skin with skin.paint (describe --skin)",
                "girdleFollow": "share of the limb's fore-and-aft swing the girdle takes (default 0.3)",
                "pivot": "\"mount\" keeps the authored root joint; otherwise it is moved across the bone to the point that keeps the bent skin's volume (report.pivots)",
                "tip": "the end: a library foot, hand or hoof id, paw_digitigrade, prims (your own shapes and contacts), or a preset sized from the limb's end radius: cap, hoof, foot, pad, claw, bird_foot ({part: hoof, params: {size: 1.2}}). By default a library tip's socket matches the limb end as built; tip.fit {length, width} (fractions of the limb's length and its end's width) states the anatomy and the scale is solved, and diagnostics.partFits says how far the socket then differs. tip.contactMode tipMesh samples the tip's rest clay for ground contacts, anatomical uses the card's heel, sole and toe (docs/native-tip-rig.md)",
                "shapes": "the prims shape list in the limb frame instead of round cones (describe --part prims). Shapes without bone are weighted along the chain; bone N binds one rigidly to the Nth bone, the last being the terminal that plants flat. A flipper is a short chain buried in the body wall with a broad blade on the terminal bone, not a leg with a paddle on the end",
                "stance": "foot roll: plantigrade, digitigrade, unguligrade or point (the tip sets it by default)",
                "bendLimits, family": "per inner joint limits, or a library joint family; the rom sweep bends a limited joint between its limits",
                "dynamics": "spring chain (freq, damping, inertia, drag, stiffen, maxDeg, gravity). Tails follow through by default; false turns it off. Clip reports list each chain's peak deflection under secondary",
                "motion": "motion role overrides"},
            "check": "rom RECIPE --joints BONE shows each joint bent, side-bent and twisted; render RECIPE --bone BONE shows the skin a bone owns",
            "source": "crates/gb-parts/src/limb.rs"}),
        _ => return None,
    })
}

/// The weight-painting format (`skin.paint` in a recipe).
pub fn describe_skin() -> Value {
    json!({
        "rig.pivots": "Exact bone names mapped to absolute [x,y,z] in ungrounded recipe units. Use rig edit --mode pivot to move a joint without reshaping the clay.",
        "skin.diffusion": "Optional mesh-edge diffusion from primitive ownership. iterations 1..256, strength and anchor 0..1. Use regions with exact bone names for local overrides. See docs/rig-controls.md.",
        "summary": "skin.paint: brush strokes applied in order to the automatic skin weights, the way a rigger paints weights. Each stroke acts in a region measured in a bone's own frame, so it stays on the same anatomy when the model changes. A stroke naming a bone without its side suffix (fore_upper) paints both sides, mirrored.",
        "surface": "On a limb or part beside uid, joined (default) uses the root blend, continuous makes a boned appendage blend into its host throughout, independent builds a separate shell per side with no automatic weight sharing. Children inherit the shell. Seat independent surfaces at the host so they stay attached. See docs/rig-controls.md.",
        "example": {"skin": {"paint": [
            {"op": "set", "bone": "fore_girdle", "value": 0.6, "region": {"along": [-0.1, 1.0], "within": 0.45, "edge": 0.4}},
            {"op": "limit", "bone": "hind_lower", "region": {"along": [0.0, 1.2], "within": 1.0}},
            {"op": "smooth", "region": {"bone": "fore_upper", "along": [-0.4, 1.1], "within": 1.5}, "iterations": 40, "strength": 0.7}]}},
        "ops": {
            "set": "blend bone's weight toward value (0..1)", "add": "add value to bone's weight (negative removes)", "scale": "multiply bone's weight by value",
            "exclude": "remove bone from this region, proportionally increasing other weights. Give a fallback bone in to for vertices with no other influence. Apply after smoothing.",
            "transfer": "move bone's weight to `to` (all of it, or `value` of it)", "limit": "bone keeps weight only inside the region",
            "smooth": "average every weight with its surface neighbours, `iterations` times (default 4) at `strength` (default 0.5): softens a seam that tears"},
        "region": {
            "dominant": "only affect vertices currently led by this bone, resolved per side before the stroke",
            "bone": "the bone whose frame measures the region (default the stroke's bone)",
            "along": "[from, to] along the bone: 0 at its head, 1 at its tail (its first child's head)",
            "within": "distance from the bone's segment, in bone lengths",
            "side": "in (toward the midline), out, front, back, up or down: the half around the bone facing that way",
            "edge": "soft edge width, in bone lengths (default 0.1)",
            "omitted": "no region paints everywhere"},
        "after": "Every vertex is renormalised to sum to 1 and keeps its 4 largest weights. report.paint lists each stroke and the vertices it reached.",
        "check": "render RECIPE --views side,three_quarter --bone BONE shows the skin a bone owns (blue none, red all); rom RECIPE --joints BONE shows what the paint does to the joint's bends. Paint the joints the rom flags name; smooth a torn seam, limit a bone that pulls skin it should not, transfer skin to the bone that should carry it.",
        "errors": "Unknown keys, ops, sides and bones are errors.",
        "source": "crates/gb-rig/src/paint.rs"})
}

pub fn describe_part(id: &str) -> Result<Value> {
    if let Some(card) = generator_card(id) { return Ok(card); }
    let specs = load_specs()?;
    let Some(s) = specs.iter().find(|x| j::s(x, "id") == Some(id)) else {
        let near: Vec<String> = search_parts(id, None, None, 5)?["results"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
        bail!("no part \"{id}\". Closest ids: {}", near.join(", "));
    };
    let g = |k: &str| s.get(k).cloned().unwrap_or(Value::Null);
    let mut controls = Map::new();
    if let Some(c) = s.get("controls").and_then(Value::as_object) {
        for (k, v) in c {
            let mut o = Map::new();
            for f in ["min", "max", "default", "changes"] { if let Some(x) = v.get(f) { o.insert(f.into(), x.clone()); } }
            controls.insert(k.clone(), Value::Object(o));
        }
    }
    let card = g("spec_card");
    let placement = json!({
        "surface parts": "seated on the clay surface along the mount normal, sunk by the family's root depth. Mount on the spine (mount), on a part (on + offset, whose direction is the normal) or on a limb (onLimb + at 0..1 along the chain + theta)",
        "size": "params.size, or span on the part: its greatest span as a multiple of the host's thickness there (span 0.9 = 0.9 of the head's depth)",
        "tips": "tip: {part: ID} seats on the chain end (describe --part chain, tip)",
        "adapt": "the library is locked: adapt a part with its controls, scale, tip.fit or a prims shape, never by editing library files",
        "check": "render RECIPE --views part:UID frames it; diagnostics.partFits gives its size, span, root, seat shift and shape ratios against the design ranges, with the fix for an extreme ratio. The close-up and the reference decide: a part right in every number can still be the wrong part"});
    Ok(json!({
        "id": id,
        "generator": catalog_generator(s),
        "summary": g("summary"), "purpose": g("purpose"), "category": g("category"), "function": g("function"),
        "construction": g("construction"), "attach": g("attach"), "controls": controls,
        "motion": g("motion"), "hinges": g("hinges"), "chain": g("chain"),
        "fit": g("fit"), "closest": g("closest"), "differs": g("differs"), "limits": g("limits"),
        "rest_pose": card.get("rest_pose").cloned().unwrap_or(Value::Null),
        "proportions": card.get("default_proportions").cloned().unwrap_or(json!([])),
        "placement": placement,
    }))
}

fn r4(v: f64) -> f64 { round_dp(v, 4) }

pub fn describe_recipe(recipe: &Recipe) -> Result<Value> {
    let lay = layout(recipe)?;
    let spine = &lay.spine;
    let u_for = |bind: &Value| -> Result<f64> {
        let a = spine.arc_of(bind[0].as_str().unwrap_or(""))?;
        let b = spine.arc_of(bind[1].as_str().unwrap_or(""))?;
        Ok(r4((a + (b - a) * bind[2].as_f64().unwrap_or(0.0)) / spine.length()))
    };
    let mut items = vec![];
    for l in recipe.limbs() {
        let uid = j::s(l, "uid").unwrap();
        items.push(json!({
            "uid": uid, "kind": "limb", "role": l.get("role").cloned().unwrap_or(Value::Null), "mirror": l.get("mirror") != Some(&Value::Bool(false)),
            "mount": l["mount"], "u": u_for(&l["mount"]["bind"])?, "tip": l.get("tip").and_then(|t| t.get("part")).cloned().unwrap_or(Value::Null),
            "bones": lay.limbs.iter().filter(|(_, e)| e.uid == uid).flat_map(|(_, e)| e.bones.clone()).collect::<Vec<_>>(),
        }));
    }
    for p in recipe.parts() {
        let uid = j::s(p, "uid").unwrap();
        let pe = lay.parts.iter().find(|e| e.uid == uid);
        items.push(json!({
            "uid": uid, "kind": "part", "part": p["part"], "on": p.get("on").cloned().unwrap_or(Value::Null),
            "mount": p.get("mount").cloned().unwrap_or(Value::Null), "u": match p.get("mount") { Some(m) => json!(u_for(&m["bind"])?), None => Value::Null },
            "origin": pe.map(|e| json!(e.origin.map(r4))).unwrap_or(Value::Null), "bone": pe.map(|e| json!(e.bone)).unwrap_or(Value::Null),
        }));
    }
    let mut stations = vec![];
    for s in j::arr(&recipe.0, "spine") {
        let mut o = s.as_object().cloned().unwrap_or_default();
        o.insert("u".into(), json!(r4(spine.arc_of(j::s(s, "id").unwrap_or(""))? / spine.length())));
        stations.push(Value::Object(o));
    }
    Ok(json!({
        "name": recipe.get("name"), "scale": recipe.0.get("scale").cloned().unwrap_or(Value::Null),
        "spine": stations, "rig": recipe.get("rig").get("spine").cloned().unwrap_or(json!([])),
        "body": recipe.get("body").get("part").cloned().unwrap_or(Value::Null),
        "items": items, "bones": lay.bones.iter().map(|b| b.name.clone()).collect::<Vec<_>>(),
        "primitives": lay.primitives.len(),
        "clips": recipe.get("expectations").get("clips").cloned().unwrap_or(json!([])),
        "generators": generator_list(),
    }))
}

pub fn new_recipe(name: &str, template: &str) -> Result<Value> {
    let text = match template {
        "quadruped" => include_str!("../templates/quadruped.json"),
        "blank" => include_str!("../templates/blank.json"),
        other => bail!("unknown template {other}; have quadruped, blank"),
    };
    let mut v: Value = serde_json::from_str(text)?;
    v["name"] = json!(name);
    Ok(v)
}

fn find_item<'a>(r: &'a mut Value, uid: &str) -> Result<(&'static str, usize)> {
    for key in ["limbs", "parts"] {
        if let Some(i) = r.get(key).and_then(Value::as_array).and_then(|a| a.iter().position(|x| j::s(x, "uid") == Some(uid))) { return Ok((key, i)); }
    }
    if let Some(i) = r.get("spine").and_then(Value::as_array).and_then(|a| a.iter().position(|x| j::s(x, "id") == Some(uid))) { return Ok(("spine", i)); }
    bail!("no limb, part or spine station with uid \"{uid}\"")
}

enum Key { Name(String), Index(usize) }
fn split_path(p: &str) -> Vec<Key> {
    p.split('.').filter(|k| !k.is_empty()).map(|k| if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) { Key::Index(k.parse().unwrap()) } else { Key::Name(k.into()) }).collect()
}
fn get_at<'a>(v: &'a Value, keys: &[Key]) -> Option<&'a Value> {
    let mut o = v;
    for k in keys { o = match k { Key::Name(n) => o.get(n)?, Key::Index(i) => o.get(*i)? }; }
    Some(o)
}
fn set_at(v: &mut Value, keys: &[Key], value: Value) -> Result<()> {
    let mut o = v;
    for (i, k) in keys.iter().enumerate() {
        let last = i == keys.len() - 1;
        let fresh = || match keys.get(i + 1) { Some(Key::Index(_)) => json!([]), _ => json!({}) };
        match k {
            Key::Name(n) => {
                let obj = o.as_object_mut().ok_or_else(|| anyhow!("cannot set {n} on a non-object"))?;
                if last { obj.insert(n.clone(), value); return Ok(()); }
                let e = obj.entry(n.clone()).or_insert_with(fresh);
                if e.is_null() { *e = fresh(); }
                o = e;
            }
            Key::Index(ix) => {
                let arr = o.as_array_mut().ok_or_else(|| anyhow!("cannot index a non-array"))?;
                while arr.len() <= *ix { arr.push(Value::Null); }
                if last { arr[*ix] = value; return Ok(()); }
                if arr[*ix].is_null() { arr[*ix] = fresh(); }
                o = &mut arr[*ix];
            }
        }
    }
    Ok(())
}

fn scale_value(v: &Value, f: f64) -> Value {
    match v {
        Value::Number(n) => json!(to_precision(n.as_f64().unwrap() * f, 10)),
        Value::Array(a) => Value::Array(a.iter().map(|x| scale_value(x, f)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), scale_value(x, f))).collect()),
        other => other.clone(),
    }
}

/// Apply ops in order to a copy; the result is validated and laid out.
pub fn apply_ops(recipe: &Value, ops: &[Value]) -> Result<(Value, Vec<Value>)> {
    let mut next = recipe.clone();
    let mut changes = vec![];
    for (n, op) in ops.iter().enumerate() {
        let name = j::s(op, "op").unwrap_or("");
        let res: Result<()> = (|| {
            match name {
                "set" | "scale" => {
                    let path = j::s(op, "path").ok_or_else(|| anyhow!("needs a path"))?;
                    let keys = split_path(path);
                    let uid = j::s(op, "uid");
                    let target: &mut Value = match uid {
                        Some(u) => { let (k, i) = find_item(&mut next, u)?; &mut next[k][i] }
                        None => &mut next,
                    };
                    let before = get_at(target, &keys).cloned();
                    let value = if name == "scale" {
                        let f = j::f(op, "factor", 1.0);
                        match &before {
                            Some(Value::Number(_)) | Some(Value::Array(_)) => scale_value(before.as_ref().unwrap(), f),
                            _ => bail!("{path} is not numeric"),
                        }
                    } else { op.get("value").cloned().unwrap_or(Value::Null) };
                    set_at(target, &keys, value.clone())?;
                    changes.push(json!({"op": name, "uid": uid, "path": path, "before": before.unwrap_or(Value::Null), "after": value}));
                }
                "add" => {
                    let key = j::s(op, "to").unwrap_or("");
                    if !["parts", "limbs", "spine"].contains(&key) { bail!("add needs \"to\": parts, limbs or spine"); }
                    if next.get(key).map_or(true, |v| !v.is_array()) { next[key] = json!([]); }
                    let arr = next[key].as_array_mut().unwrap();
                    let at = op.get("index").and_then(Value::as_u64).map(|i| i as usize).unwrap_or(arr.len()).min(arr.len());
                    let item = op.get("item").cloned().unwrap_or(Value::Null);
                    arr.insert(at, item.clone());
                    changes.push(json!({"op": "add", "to": key, "uid": item.get("uid").or(item.get("id")).cloned().unwrap_or(Value::Null), "index": at}));
                }
                "remove" => {
                    let uid = j::s(op, "uid").unwrap_or("");
                    let (key, i) = find_item(&mut next, uid)?;
                    let deps: Vec<String> = j::arr(&next, "parts").iter().filter(|p| j::s(p, "on") == Some(uid)).filter_map(|p| j::s(p, "uid").map(String::from)).collect();
                    if !deps.is_empty() { bail!("parts {} are mounted on {uid}; remove or move them first", deps.join(", ")); }
                    next[key].as_array_mut().unwrap().remove(i);
                    changes.push(json!({"op": "remove", "uid": uid}));
                }
                "rename" => {
                    let uid = j::s(op, "uid").unwrap_or("").to_string();
                    let to = op.get("to").cloned().unwrap_or(Value::Null);
                    let (key, i) = find_item(&mut next, &uid)?;
                    if next[key][i].get("uid").is_none() { bail!("rename applies to limbs and parts"); }
                    next[key][i]["uid"] = to.clone();
                    if let Some(parts) = next.get_mut("parts").and_then(Value::as_array_mut) {
                        for p in parts { if j::s(p, "on") == Some(uid.as_str()) { p["on"] = to.clone(); } }
                    }
                    changes.push(json!({"op": "rename", "uid": uid, "to": to}));
                }
                other => bail!("unknown op \"{other}\""),
            }
            Ok(())
        })();
        res.map_err(|e| anyhow!("op {n} ({name}): {e}"))?;
    }
    let r = Recipe::from_value(next.clone())?;
    layout(&r)?;
    Ok((next, changes))
}

pub fn bind_for_u(recipe: &Recipe, u: f64) -> Result<Value> {
    Ok(recipe.spine()?.bind_for_u(u))
}

#[derive(Default, Clone, Debug)]
pub struct Where { pub uid: Option<String>, pub u: Option<f64>, pub theta: Option<f64>, pub depth: Option<f64>, pub bind: Option<Value>, pub on: Option<String>, pub on_limb: Option<String> }

pub fn attach_item(recipe: &Value, shape: &Value, w: &Where) -> Result<(Value, Value)> {
    let mut item = shape.clone();
    if let Some(u) = &w.uid { item["uid"] = json!(u); }
    if let Some(limb_uid) = &w.on_limb {
        let surface = item.get("part").and_then(Value::as_str).is_some_and(|id|
            gb_parts::library::spec(id)["attach"]["kind"] == "surface");
        if surface {
            item["onLimb"] = json!(limb_uid);
            item.as_object_mut().unwrap().remove("on");
            item.as_object_mut().unwrap().remove("mount");
            if let Some(u) = w.u { item["at"] = json!(u); }
            if let Some(t) = w.theta { item["theta"] = json!(t); }
        } else {
            let mut next = recipe.clone();
            let part = item.get("part").cloned().ok_or_else(|| anyhow!("a limb tip needs a \"part\""))?;
            let limb = next.get_mut("limbs").and_then(Value::as_array_mut).and_then(|a| a.iter_mut().find(|l| j::s(l, "uid") == Some(limb_uid.as_str()))).ok_or_else(|| anyhow!("no limb {limb_uid}"))?;
            let mut tip = json!({"part": part});
            for key in ["params", "forward", "up", "fit", "rot", "contactMode"] {
                if let Some(value) = item.get(key) { tip[key] = value.clone(); }
            }
            limb["tip"] = tip;
            let r = Recipe::from_value(next.clone())?;
            layout(&r)?;
            return Ok((next, json!({"op": "attach", "tip": part, "on": limb_uid})));
        }
    }
    let uid = j::s(&item, "uid").ok_or_else(|| anyhow!("shape needs a uid (or pass --uid)"))?.to_string();
    let is_limb = item.get("segments").is_some_and(Value::is_array);
    let obj = item.as_object_mut().ok_or_else(|| anyhow!("shape must be an object"))?;
    if let Some(on) = &w.on {
        if is_limb { bail!("limbs mount on the spine, not on parts"); }
        obj.insert("on".into(), json!(on));
        obj.remove("onLimb");
        obj.remove("mount");
    } else if w.on_limb.is_none() && (w.bind.is_some() || w.u.is_some() || w.theta.is_some() || w.depth.is_some()) {
        let prev = obj.get("mount").cloned().unwrap_or(json!({}));
        let r = Recipe(recipe.clone());
        let bind = match (&w.bind, w.u) { (Some(b), _) => b.clone(), (None, Some(u)) => bind_for_u(&r, u)?, _ => prev.get("bind").cloned().unwrap_or(Value::Null) };
        if bind.is_null() { bail!("give --u or --bind"); }
        obj.insert("mount".into(), json!({"bind": bind, "theta": w.theta.or(j::fo(&prev, "theta")).unwrap_or(0.0), "depth": w.depth.or(j::fo(&prev, "depth")).unwrap_or(1.0)}));
        obj.remove("on");
        obj.remove("onLimb");
    }
    let key = if is_limb { "limbs" } else { "parts" };
    let mount = item.get("mount").cloned().unwrap_or(Value::Null);
    let on = item.get("on").cloned().unwrap_or(Value::Null);
    let exists = j::arr(recipe, key).iter().any(|x| j::s(x, "uid") == Some(uid.as_str()));
    if exists {
        let mut next = recipe.clone();
        let arr = next[key].as_array_mut().unwrap();
        let i = arr.iter().position(|x| j::s(x, "uid") == Some(uid.as_str())).unwrap();
        arr[i] = item;
        let r = Recipe::from_value(next.clone())?;
        layout(&r)?;
        return Ok((next, json!({"op": "replace", "uid": uid, "mount": mount, "on": on})));
    }
    let (next, _) = apply_ops(recipe, &[json!({"op": "add", "to": key, "item": item})])?;
    Ok((next, json!({"op": "attach", "uid": uid, "mount": mount, "on": on})))
}

pub fn surface_point(recipe: &Recipe, p: V3) -> Result<Value> {
    let lay = layout(recipe)?;
    let spine: &Spine = &lay.spine;
    let g = |bind: &Value| -> f64 { let f = spine.frame_at(bind).unwrap(); dot(sub(p, f.center), f.tangent) };
    let st = &spine.stations;
    let mut bind: Option<Value> = None;
    let mut best_d = f64::INFINITY;
    for i in 0..st.len() - 1 {
        let at = |t: f64| json!([st[i].id, st[i + 1].id, t]);
        let n = 24;
        for k in 0..n {
            let (mut lo, mut hi) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
            let mut glo = g(&at(lo));
            let ghi = g(&at(hi));
            if glo * ghi > 0.0 { continue; }
            for _ in 0..40 {
                let mid = (lo + hi) / 2.0;
                let gm = g(&at(mid));
                if glo * gm <= 0.0 { hi = mid } else { lo = mid; glo = gm; }
            }
            let t = (lo + hi) / 2.0;
            let c = spine.frame_at(&at(t))?.center;
            let d = len(sub(p, c));
            if d < best_d { best_d = d; bind = Some(at(t)); }
        }
    }
    let bind = match bind { Some(b) => b, None => bind_for_u(recipe, spine.project(p) / spine.length())? };
    let f = spine.frame_at(&bind)?;
    let (a0, a1) = (spine.arc_of(bind[0].as_str().unwrap())?, spine.arc_of(bind[1].as_str().unwrap())?);
    let t = bind[2].as_f64().unwrap();
    let u = (a0 + (a1 - a0) * t) / spine.length();
    let bind = json!([bind[0], bind[1], round_dp(t, 6)]);
    let d = sub(p, f.center);
    let side = if p[0] < 0.0 { -1.0 } else { 1.0 };
    let lat = (d[0] * f.lateral[0]) * side / f.w;
    let up = dot(d, f.up) / f.h;
    let theta = up.atan2(lat) * 180.0 / std::f64::consts::PI;
    let depth = hypot2(lat, up);
    let (mut bd, mut tag, mut bone) = (f64::INFINITY, Value::Null, Value::Null);
    for q in &lay.primitives {
        let v = q.sdf(p);
        if v < bd {
            bd = v;
            tag = if q.tag.is_empty() { Value::Null } else { json!(q.tag) };
            bone = q.bone_name().map(|b| json!(b)).unwrap_or(Value::Null);
        }
    }
    Ok(json!({
        "point": p, "u": r4(u),
        "mount": {"bind": bind, "theta": round_dp(theta, 4), "depth": round_dp(depth, 6)},
        "side": if side > 0.0 { "left (+X)" } else { "right (-X, mirror of the left mount)" },
        "trunkBone": lay.trunk.bone_at(spine.project(p)),
        "clay": {"distance": r4(bd), "inside": bd < 0.0, "nearest": tag, "bone": bone},
        "note": "Coordinates are creature units before the ground shift (recipe space).",
    }))
}
