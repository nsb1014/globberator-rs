//! MCP server over stdio (JSON-RPC 2.0, one message per line). Tools mirror
//! the CLI commands; results are JSON text, and renders attach their contact
//! sheet as an image so the agent sees it directly.
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const PROTOCOL: &str = "2025-06-18";

fn s(desc: &str) -> Value { json!({"type": "string", "description": desc}) }
fn n(desc: &str) -> Value { json!({"type": "number", "description": desc}) }
fn b(desc: &str) -> Value { json!({"type": "boolean", "description": desc}) }
fn arr(desc: &str) -> Value { json!({"type": "array", "items": {"type": "string"}, "description": desc}) }

fn tool(name: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": desc, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

pub fn tools() -> Vec<Value> {
    vec![
        tool("rig", "Fit a starting skeleton to reference landmarks or refine a rest rig. Inspect shows skeleton, clay, weights and articulation. Pose exercises custom rotations. Optimize searches weights and pivots while preserving shape.", json!({
            "action":s("inspect | fit | edit | pose | optimize"), "recipe":s("recipe path"),
            "out":s("output directory, or fresh recipe file for edit"), "joints":s("comma-separated bone names"),
            "top":n("inspect joint count"), "mode":s("construct or pivot for edit"), "bone":s("exact bone name for edit"),
            "delta":s("x,y,z in recipe units for edit"), "mirror":b("edit a paired limb symmetrically"),
            "spec":s("fit or pose JSON path"), "rounds":n("optimization rounds, 1 to 4"), "preserve_shape":b("always enabled for rig optimization")
        }), &["action","recipe","out"]),
        tool("anatomy", "Validate pinned proportions, landmark positions and silhouette profiles.", json!({"action":s("validate"),"recipe":s("recipe path"),"views":s("optional comma-separated profiles")}), &["action","recipe"]),
        tool("reference", "Measure PNG landmarks and silhouettes, list project standards, promote a finished passing run as a named standard, or use a saved standard.", json!({"action":s("list | promote | use | measure"),"spec":s("measurement JSON for a reference PNG"),"name":s("standard name, or none for use"),"dir":s("finished run to promote"),"project":s("project directory")}), &["action"]),
        tool("preset", "Derive an editable local preset or apply one to a new recipe.", json!({"action":s("list | derive | apply"),"kind":s("part | motion | local-part | limb | clip"),"id":s("library ID or local UID"),"recipe":s("source recipe"),"preset":s("preset path for apply"),"uid":s("destination name or target limb"),"project":s("project directory"),"out":s("new file path")}), &["action"]),
        tool("inspect", "Render selected clipping frames with affected regions highlighted.", json!({"recipe":s("recipe path"),"out":s("directory"),"clips":s("clip names separated by commas"),"top":n("maximum events")}), &["recipe","out"]),
        tool("study", "Preview skeleton motion, trajectories and projected angles against optional observations.", json!({"recipe":s("recipe path"),"spec":s("study JSON path"),"out":s("directory"),"draft":b("use layout without meshing, with approximate grounding and pivots")}), &["recipe","spec","out"]),
        tool("optimize", "Search bounded recipe variables against quality objectives. Review candidate.json and optimization.json.", json!({"recipe":s("recipe path"),"spec":s("optimization specification file"),"out":s("directory")}), &["recipe","spec","out"]),
        tool("new", "Start a recipe from a template (quadruped builds and animates as is).", json!({"out": s("recipe path to write"), "name": s("creature name"), "template": s("quadruped | blank")}), &["out"]),
        tool("search", "Rank library parts for a term.", json!({"term": s("shape, function or host"), "category": s("filter"), "host": s("filter"), "limit": n("max results")}), &["term"]),
        tool("describe", "Describe a recipe (uids, mounts, bones), a library part or generator (limbs: chain), the implemented generators, the weight-painting format (skin), or (motion) the animator's view of a recipe: clips it can play, gait numbers, limb roles and stances, dynamics chains.", json!({"recipe": s("recipe path"), "part": s("part id"), "generators": b("list generators"), "skin": b("the skin.paint weight-painting format"), "motion": s("recipe path for the motion view")}), &[]),
        tool("animations", "Motion library (348 studies, 15 body plans): list the studies that fit a rig with ready/reference_only/incompatible status and pose-sheet paths, or bake selected ready entries into a checked GLB.", json!({"action": s("list | bake"), "recipe": s("recipe path"), "type": s("body plan to inspect (list)"), "entry": arr("entry ids to bake, e.g. pawed_quadruped.walk"), "out": s("output dir (bake)")}), &["action", "recipe"]),
        tool("surface", "Spine mount (u, bind, theta, depth) and nearest clay for a recipe-space point.", json!({"recipe": s("recipe path"), "x": n("x"), "y": n("y"), "z": n("z")}), &["recipe", "x", "y", "z"]),
        tool("attach", "Mount a shape (part or limb JSON file) on the spine, a part, or a limb tip.", json!({"recipe": s("recipe path"), "shape": s("shape JSON path"), "out": s("output recipe path"), "uid": s("uid"), "u": n("arc fraction 0..1"), "theta": n("degrees"), "depth": n("fraction of radius"), "bind": s("A,B,T"), "on": s("host part uid"), "on_limb": s("limb uid for a tip")}), &["recipe", "shape", "out"]),
        tool("apply", "Edit a recipe with set/scale/add/remove/rename ops (JSON file of ops).", json!({"recipe": s("recipe path"), "ops": s("ops JSON path"), "out": s("output recipe path")}), &["recipe", "ops", "out"]),
        tool("build", "Build the game GLB (LODs, baked textures, clips, sockets, collision) and sidecar.", json!({"recipe": s("recipe path"), "out": s("output dir"), "no_anim": b("static"), "clips": s("a,b"), "root_motion": b("root motion"), "dense": b("dense clay, no LODs"), "texture": n("texture size"), "lods": s("20000,8000,3000"), "check": b("also run the hard gates")}), &["recipe", "out"]),
        tool("check", "Build, then run the five hard gates (valid GLB, clips loop, feet planted, no detached/missing geometry, deterministic) and report flags (range of motion, clipping, rest-pose fusion) and diagnostics.", json!({"recipe": s("recipe path"), "out": s("output dir"), "texture": n("texture size")}), &["recipe"]),
        tool("rom", "Range-of-motion sweep: every joint bent, side-bent and twisted alone on the skin as built, within its limits (bendLimits or a library family) or default ranges. Reports volume change and folded surface per pose, flags, and shows a strip per named (or worst) joint.", json!({"recipe": s("recipe path"), "out": s("output dir"), "joints": s("bone names, comma-separated"), "top": n("strips for the N worst joints (default 8)"), "voxel": n("clay voxel size")}), &["recipe", "out"]),
        tool("render", "Render review views (or clip frames) of a recipe or GLB; returns files and shows the contact sheet.", json!({"recipe": s("recipe path"), "glb": s("GLB path instead of recipe"), "lod": n("LOD index"), "out": s("output dir"), "views": s("side,front,three_quarter,top,rear,head,paw,paw_side,low_side"), "clip": s("clip name"), "frames": n("frames"), "bone": s("weight heat map of a bone"), "wire": b("wireframe overlay"), "size": s("WxH")}), &["out"]),
        tool("video", "Record clips to MP4 (needs ffmpeg).", json!({"recipe": s("recipe path"), "glb": s("GLB path"), "out": s("mp4 path"), "clips": s("a,b"), "view": s("view"), "seconds": n("seconds per clip"), "fps": n("fps"), "size": s("WxH")}), &["out"]),
        tool("run", "Iteration workflow: init | candidate | accept | reject | status | finish.", json!({"rig_only":b("skip animation during candidate review"),"project":s("project directory for init"),"standard":s("standard name or none for init"),"step": s("init|candidate|accept|reject|status|finish"), "dir": s("run dir"), "recipe": s("recipe path (init, candidate)"), "note": s("what changed and why / review note"), "brief": s("brief (init)"), "reference": arr("reference PNGs (init)"), "ratios": s("JSON file {name: ratio} measured on the reference (init)"), "views": s("views (candidate)"), "clips": s("clip strips (candidate)"), "ref_view": s("view to compare with the reference (candidate)"), "id": s("candidate id"), "texture": n("texture size (finish)"), "seconds": n("seconds per clip (finish)")}), &["step", "dir"]),
    ]
}

fn flag(argv: &mut Vec<String>, k: &str, v: &Value) {
    match v {
        Value::Bool(true) => argv.push(format!("--{k}")),
        Value::Bool(false) | Value::Null => {}
        Value::String(s) => { argv.push(format!("--{k}")); argv.push(s.clone()); }
        Value::Number(x) => { argv.push(format!("--{k}")); argv.push(x.to_string()); }
        Value::Array(a) => for x in a { flag(argv, k, x) },
        _ => {}
    }
}

/// MCP arguments → CLI argv.
pub fn to_argv(name: &str, args: &Value) -> Vec<String> {
    let g = |k: &str| args.get(k).and_then(Value::as_str).map(String::from);
    let mut argv = vec![name.to_string()];
    let mut used: Vec<&str> = vec![];
    match name {
        "reference" => {
            argv.push(g("action").unwrap_or_default());
            if let Some(n) = g("name") { argv.push(n); }
            used.extend(["action","name"]);
        }
        "preset" => {
            let action=g("action").unwrap_or_default();
            let fields=if action=="derive" { ["kind","id"] } else { ["recipe","preset"] };
            argv.push(action);
            if argv[1]!="list" { for field in fields { argv.push(g(field).unwrap_or_default()); used.push(field); } }
            used.push("action");
        }
        "search" => { argv.push(g("term").unwrap_or_default()); used.push("term"); }
        "describe" | "build" | "check" | "render" | "video" | "rom" | "inspect" | "study" | "optimize" => { if let Some(r) = g("recipe") { argv.push(r); } used.push("recipe"); }
        "surface" => { argv.push(g("recipe").unwrap_or_default()); for k in ["x", "y", "z"] { argv.push(args.get(k).map(|v| v.to_string()).unwrap_or_default()); } used.extend(["recipe", "x", "y", "z"]); }
        "attach" => { argv.push(g("recipe").unwrap_or_default()); argv.push(g("shape").unwrap_or_default()); used.extend(["recipe", "shape"]); }
        "apply" => { argv.push(g("recipe").unwrap_or_default()); argv.push(g("ops").unwrap_or_default()); used.extend(["recipe", "ops"]); }
        "rig" | "animations" | "anatomy" => { argv.push(g("action").unwrap_or_default()); argv.push(g("recipe").unwrap_or_default()); used.extend(["action", "recipe"]); }
        "run" => {
            let step = g("step").unwrap_or_default();
            argv.push(step.clone());
            argv.push(g("dir").unwrap_or_default());
            used.extend(["step", "dir"]);
            if step == "candidate" { argv.push(g("recipe").unwrap_or_default()); used.push("recipe"); }
        }
        _ => {}
    }
    if let Some(o) = args.as_object() {
        for (k, v) in o {
            if used.contains(&k.as_str()) { continue; }
            flag(&mut argv, &k.replace('_', "-"), v);
        }
    }
    argv
}

fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { if i <= c.len() { out.push(T[(v >> (18 - 6 * i) & 63) as usize] as char) } else { out.push('=') } }
    }
    out
}

fn call(name: &str, args: &Value) -> Value {
    let argv = to_argv(name, args);
    match gb_tools::cmd::dispatch(&argv) {
        Ok(v) => {
            let mut content = vec![json!({"type": "text", "text": gb_tools::jsfmt::pretty(&v)})];
            // Show the contact sheet (render, run candidate/finish) so the agent looks at it.
            let sheet = v.get("contactSheet").or_else(|| v.get("candidate").and_then(|c| c.get("contactSheet"))).and_then(Value::as_str);
            let comparison = v.get("candidate").unwrap_or(&v)["standardComparison"]["contactSheet"].as_str();
            let rig_sheets = ["claySheet", "weightSheet", "articulationSheet"].map(|key| v[key].as_str());
            for p in [sheet, comparison].into_iter().chain(rig_sheets).flatten() {
                if let Ok(bytes) = std::fs::read(p) { content.push(json!({"type": "image", "data": b64(&bytes), "mimeType": "image/png"})); }
            }
            // Range-of-motion strips (rom): the first four, worst first.
            for p in v.get("strips").and_then(Value::as_array).into_iter().flatten().take(4).filter_map(Value::as_str) {
                if let Ok(bytes) = std::fs::read(p) { content.push(json!({"type": "image", "data": b64(&bytes), "mimeType": "image/png"})); }
            }
            json!({"content": content, "isError": false})
        }
        Err(e) => json!({"content": [{"type": "text", "text": json!({"error": format!("{e:#}")}).to_string()}], "isError": true}),
    }
}

pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "globberator", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Neutral-clay creature builder for game assets. Read AGENTS.md in the repository for the loop: new -> apply/attach -> run candidate (look at renders) -> accept/reject -> run finish (gates, MP4, contact sheet) -> human approval.",
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => call(msg["params"]["name"].as_str().unwrap_or(""), &msg["params"]["arguments"]),
        _ if id.is_none() => return None, // notifications
        _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not found: {method}")}})),
    };
    id.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn serve() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() { continue; }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}})),
        };
        if let Some(r) = reply { writeln!(out, "{}", serde_json::to_string(&r)?)?; out.flush()?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol() {
        let init = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "globberator");
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let list = handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "check"));
        let err = handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "describe", "arguments": {"part": "no_such_part"}}})).unwrap();
        assert_eq!(err["result"]["isError"], true);
        assert_eq!(handle(&json!({"jsonrpc": "2.0", "id": 4, "method": "bogus"})).unwrap()["error"]["code"], -32601);
    }
    #[test]
    fn argv_mapping() {
        assert_eq!(to_argv("anatomy",&json!({"action":"validate","recipe":"r","views":"top"})),["anatomy","validate","r","--views","top"]);
        assert_eq!(to_argv("reference",&json!({"action":"measure","spec":"m"})),["reference","measure","--spec","m"]);
        assert_eq!(to_argv("rig",&json!({"action":"edit","recipe":"r","mode":"pivot","mirror":true,"delta":"0,0,1"})),["rig","edit","r","--mode","pivot","--mirror","--delta","0,0,1"]);
        assert_eq!(to_argv("rig",&json!({"action":"optimize","recipe":"r","preserve_shape":true})),["rig","optimize","r","--preserve-shape"]);
        assert_eq!(to_argv("preset",&json!({"action":"derive","kind":"clip","id":"spin","recipe":"r"})),["preset","derive","clip","spin","--recipe","r"]);
        assert_eq!(to_argv("preset",&json!({"action":"apply","preset":"p","recipe":"r","out":"o"})),["preset","apply","r","p","--out","o"]);
        assert_eq!(to_argv("reference",&json!({"action":"promote","name":"v1","dir":"run"})),["reference","promote","v1","--dir","run"]);
        assert_eq!(to_argv("inspect",&json!({"recipe":"r","out":"o"})),["inspect","r","--out","o"]);
        assert_eq!(to_argv("study",&json!({"recipe":"r","spec":"s","out":"o","draft":true})),["study","r","--spec","s","--out","o","--draft"]);
        assert_eq!(to_argv("optimize",&json!({"recipe":"r","spec":"s","out":"o"})),["optimize","r","--spec","s","--out","o"]);
        assert_eq!(to_argv("surface", &json!({"recipe": "r.json", "x": 0, "y": 1.5, "z": -0.2})), ["surface", "r.json", "0", "1.5", "-0.2"]);
        assert_eq!(to_argv("run", &json!({"step": "candidate", "dir": "d", "recipe": "r.json", "note": "n", "ref_view": "side"})),
                   ["run", "candidate", "d", "r.json", "--note", "n", "--ref-view", "side"]);
        assert_eq!(to_argv("build", &json!({"recipe": "r", "out": "o", "no_anim": true, "dense": false})), ["build", "r", "--out", "o", "--no-anim"]);
        assert_eq!(to_argv("animations", &json!({"action": "bake", "recipe": "r", "entry": ["a.walk", "a.run"], "out": "o"})), ["animations", "bake", "r", "--entry", "a.walk", "--entry", "a.run", "--out", "o"]);
    }
    #[test]
    fn base64() { assert_eq!(b64(b"Man"), "TWFu"); assert_eq!(b64(b"Ma"), "TWE="); assert_eq!(b64(b"M"), "TQ=="); }
}
