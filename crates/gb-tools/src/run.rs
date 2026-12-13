//! Iteration workflow: numbered candidates, each with its recipe, renders,
//! report and a note on what changed and why. `accept` promotes one;
//! `reject` rolls back to the last accepted; `finish` builds the deliverable,
//! runs the gates and renders the MP4 + contact sheet for the human gate.
use crate::render::{render_one, render_video, render_views, RenderArgs, Source};
use anyhow::{anyhow, bail, Context, Result};
use gb_core::{json as j, Recipe};
use gb_render::{contact_sheet, Image};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn state_path(dir: &Path) -> PathBuf { dir.join("run.json") }
fn load(dir: &Path) -> Result<Value> {
    let p = state_path(dir);
    Ok(serde_json::from_str(&std::fs::read_to_string(&p).with_context(|| format!("{} (run `run init` first)", p.display()))?)?)
}
fn save(dir: &Path, v: &Value) -> Result<()> { std::fs::write(state_path(dir), crate::jsfmt::pretty(v) + "\n")?; Ok(()) }

/// `ratios`: optional JSON file {name: ratio} of spans measured on the reference
/// (same names as `proportions` in a candidate report).
pub fn init(dir: &Path, recipe: &Path, brief: Option<&str>, references: &[String], ratios: Option<&Path>) -> Result<Value> {
    init_project(dir,recipe,brief,references,ratios,&crate::project::folder(None)?,None)
}

pub fn init_project(dir: &Path, recipe: &Path, brief: Option<&str>, references: &[String], ratios: Option<&Path>, project: &Path, standard: Option<&str>) -> Result<Value> {
    if state_path(dir).exists() { bail!("{} already holds a run", dir.display()); }
    let selected = crate::project::selected(project, standard)?;
    let disabled = standard == Some("none") || (standard.is_none() && std::fs::read_to_string(project.join("active"))
        .is_ok_and(|s| s.trim() == "none"));
    let standard_status = if selected.is_some() { "pinned" } else if disabled { "disabled" } else { "missing" };
    let standard = selected;
    std::fs::create_dir_all(dir.join("candidates"))?;
    let initial = Recipe::load(recipe)?;
    let mut refs = vec![];
    for (i, r) in references.iter().enumerate() {
        let src = Path::new(r);
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
        let dst = dir.join(format!("reference_{i}.{ext}"));
        std::fs::copy(src, &dst).with_context(|| format!("copy reference {r}"))?;
        refs.push(dst.display().to_string());
    }
    let ratios: Value = match ratios { Some(p) => serde_json::from_str(&std::fs::read_to_string(p).with_context(|| p.display().to_string())?)?, None => Value::Null };
    let state = json!({"anatomy":initial.get("anatomy"),"format": "globberator.run", "project": project, "standard": standard, "standardStatus": standard_status, "version": 1, "brief": brief, "references": refs, "referenceRatios": ratios, "start": recipe.display().to_string(), "candidates": [], "accepted": null});
    save(dir, &state)?;
    Ok(json!({"project":project,"standard":standard,"standardStatus":standard_status,"standardNote":standard_note(&state), "run": dir.display().to_string(), "references": refs, "next": "globberator run candidate DIR RECIPE.json --note \"what changed and why\""}))
}

fn standard_note(state: &Value) -> Value {
    match state["standardStatus"].as_str() {
        Some("pinned" | "disabled") => Value::Null,
        _ if state["standard"].is_string() => Value::Null, // a run started before standardStatus
        _ => json!("No project standard is pinned. Review against the brief and reference; after approving a finished export, run `globberator reference promote NAME --dir RUN` to compare future runs."),
    }
}

/// Reference image beside the matching render (PNG references only).
fn side_by_side(reference: &Path, render: &Image) -> Result<Image> {
    let bytes = std::fs::read(reference)?;
    let (w, h, rgba) = Image::load_png(&bytes).context("reference must be a PNG for side-by-side comparison")?;
    // Scale the reference to the render height (nearest).
    let th = render.h;
    let tw = (w as f64 * th as f64 / h as f64).round() as usize;
    let mut img = Image::new(tw, th, [255; 3]);
    for y in 0..th { for x in 0..tw {
        let (sx, sy) = ((x * w / tw).min(w - 1), (y * h / th).min(h - 1));
        let p = &rgba[4 * (sy * w + sx)..];
        img.set(x, y, [p[0], p[1], p[2]]);
    } }
    let mut out = Image::new(tw + render.w, th, [255; 3]);
    out.blit(&img, 0, 0);
    out.blit(render, tw, 0);
    out.text(8, 8, "REFERENCE", 2, [200, 30, 30]);
    out.text(tw + 8, 8, "CANDIDATE", 2, [200, 30, 30]);
    Ok(out)
}

pub struct CandidateArgs<'a> { pub note: &'a str, pub views: Vec<String>, pub clips: Vec<String>, pub ref_view: Option<String> }

pub fn candidate(dir: &Path, recipe_path: &Path, a: &CandidateArgs) -> Result<Value> {
    candidate_with_motion(dir, recipe_path, true, a)
}

pub fn candidate_with_motion(dir: &Path, recipe_path: &Path, with_motion: bool, a: &CandidateArgs) -> Result<Value> {
    if !with_motion && !a.clips.is_empty() { bail!("--rig-only cannot be combined with --clips"); }
    let mut state = load(dir)?;
    let n = state["candidates"].as_array().unwrap().len();
    let id = format!("{n:03}");
    let cdir = dir.join("candidates").join(&id);
    std::fs::create_dir_all(&cdir)?;
    let recipe = Recipe::load(recipe_path)?;
    require_reference(&state, &recipe)?;
    std::fs::write(cdir.join("recipe.json"), crate::jsfmt::pretty(&recipe.0) + "\n")?;
    let src = Source::from_recipe(&recipe, None, with_motion)?;
    let anatomy = match &src {
        Source::Asset { asset, .. } => crate::anatomy::validate(&recipe, asset)?,
        _ => unreachable!("candidate source comes from a recipe"),
    };
    let rdir = cdir.join("renders");
    let ra = RenderArgs { views: a.views.clone(), width: 900, height: 600, ..Default::default() };
    let views = render_views(&src, &rdir, &ra, "")?;
    let mut strips = vec![];
    for c in &a.clips {
        let r = render_views(&src, &rdir, &RenderArgs { views: vec!["side".into()], clip: Some(c.clone()), frames: 8, width: 600, height: 400, ..Default::default() }, "")?;
        strips.push(r["files"].as_array().unwrap().last().cloned().unwrap_or(Value::Null));
    }
    let mut compare = Value::Null;
    if let (Some(rv), Some(r0)) = (&a.ref_view, state["references"].as_array().and_then(|r| r.first()).and_then(Value::as_str)) {
        let img = render_one(&src, rv, None, 0.0, &RenderArgs { width: 900, height: 600, ..Default::default() })?;
        match side_by_side(Path::new(r0), &img) {
            Ok(sb) => { let f = rdir.join(format!("compare_{rv}.png")); sb.save(&f)?; compare = json!(f.display().to_string()); }
            Err(e) => compare = json!(format!("no comparison: {e}")),
        }
    }
    let comparison = crate::project::compare(&state, &src, &rdir, &a.clips)?;
    let describe = crate::ops::describe_recipe(&recipe)?;
    let clip_report: Vec<Value> = match &src { Source::Asset { clips, .. } => clips.iter().map(|c| c.report.clone()).collect(), _ => vec![] };
    let (proportions, vs_reference, rest_pose, rom, rom_strips) = match src {
        Source::Asset { asset: owned, .. } => {
            let asset = &owned;
            let p = crate::diag::proportions(asset);
            let c = crate::diag::compare_proportions(&p, &state["referenceRatios"]);
            // The rest-pose and range-of-motion checks need no clips: run both
            // at every candidate, and strip every joint the sweep flags.
            let apps = crate::diag::appendages(&recipe, asset);
            let fusion = crate::diag::rest_fusion(asset, &apps);
            let (js, clip, report) = crate::rom::sweep(asset, &recipe, &apps);
            let flags = crate::gates::rom_flags(&report);
            let mut names: Vec<String> = flags.iter().filter_map(|f| f["bone"].as_str().map(String::from)).collect();
            names.sort();
            names.dedup();
            let rest = json!(crate::gates::rest_flags(&fusion));
            let strips = crate::rom::strips(owned, &js, clip, &report, &names, &rdir.join("rom"))?;
            (p, c, rest, json!(flags), json!(strips))
        }
        _ => (Value::Null, Value::Null, Value::Null, Value::Null, Value::Null),
    };
    let report = json!({"anatomy":anatomy,"describe": describe, "clips": clip_report, "proportions": proportions, "proportionsVsReference": vs_reference, "restPose": rest_pose, "rom": rom, "romStrips": rom_strips});
    std::fs::write(cdir.join("report.json"), crate::jsfmt::pretty(&report) + "\n")?;
    let entry = json!({"anatomy":anatomy,"rigOnly":!with_motion,"standardComparison": comparison,"standardNote":standard_note(&state), "id": id, "note": a.note, "status": "pending", "recipe": cdir.join("recipe.json").display().to_string(),
        "contactSheet": views["contactSheet"], "compare": compare, "strips": strips, "renders": views["files"],
        "proportionsVsReference": vs_reference, "restPose": rest_pose, "rom": rom, "romStrips": rom_strips, "report": cdir.join("report.json").display().to_string()});
    state["candidates"].as_array_mut().unwrap().push(entry.clone());
    save(dir, &state)?;
    Ok(json!({"candidate": entry, "look": "Compare the reference-matched view with the reference, then check the complementary view, the head and paw close-ups, the strips of any clip you changed and the range-of-motion strips (romStrips). Look for anatomy, not checkboxes: feet standing on their pads, joints folding the way the animal's do, ears, horns and fins standing clear of the head and body, a smooth neck-to-chest taper, a tail that continues the spine. Name each finding by view, frame or joint pose (side: muzzle too short; walk 0.30 s, rear: web between hind legs), fix the skin before judging motion, then accept or reject."}))
}

fn pick<'a>(state: &'a mut Value, id: Option<&str>) -> Result<&'a mut Value> {
    let c = state["candidates"].as_array_mut().unwrap();
    match id {
        Some(i) => c.iter_mut().find(|x| x["id"] == i).ok_or_else(|| anyhow!("no candidate {i}")),
        None => c.iter_mut().rev().find(|x| x["status"] == "pending").ok_or_else(|| anyhow!("no pending candidate")),
    }
}

fn require_reference(state: &Value, recipe: &Recipe) -> Result<()> {
    if !state["anatomy"].is_null() && crate::jsfmt::normalize(recipe.get("anatomy").clone()) != state["anatomy"] {
        bail!("run anatomy changed or missing. Start a new run to change the reference");
    }
    Ok(())
}

pub fn accept(dir: &Path, id: Option<&str>, note: Option<&str>) -> Result<Value> {
    let mut state = load(dir)?;
    let c = pick(&mut state, id)?;
    if c["anatomy"]["pass"] == false { bail!("correct required anatomy checks before accepting"); }
    c["status"] = json!("accepted");
    if let Some(n) = note { c["review"] = json!(n); }
    let (cid, recipe) = (c["id"].clone(), c["recipe"].clone());
    state["accepted"] = cid.clone();
    save(dir, &state)?;
    Ok(json!({"accepted": cid, "recipe": recipe}))
}

pub fn reject(dir: &Path, id: Option<&str>, note: Option<&str>) -> Result<Value> {
    let mut state = load(dir)?;
    let c = pick(&mut state, id)?;
    c["status"] = json!("rejected");
    if let Some(n) = note { c["review"] = json!(n); }
    let cid = c["id"].clone();
    let back = match state["accepted"].as_str() {
        Some(a) => state["candidates"].as_array().unwrap().iter().find(|x| x["id"] == a).map(|x| x["recipe"].clone()).unwrap_or(Value::Null),
        None => state["start"].clone(),
    };
    save(dir, &state)?;
    Ok(json!({"rejected": cid, "rollback": back, "next": "edit the rollback recipe and submit a new candidate"}))
}

pub fn status(dir: &Path) -> Result<Value> { load(dir) }

/// Build the accepted candidate, run the gates (with a determinism rebuild),
/// render the review MP4 and the final contact sheet.
pub fn finish(dir: &Path, opts: &crate::BuildOptions, video_seconds: f64) -> Result<Value> {
    let state = load(dir)?;
    let acc = state["accepted"].as_str().ok_or_else(|| anyhow!("no accepted candidate"))?;
    let rp = state["candidates"].as_array().unwrap().iter().find(|x| x["id"] == acc).and_then(|x| x["recipe"].as_str()).unwrap().to_string();
    let recipe = Recipe::load(Path::new(&rp))?;
    require_reference(&state, &recipe)?;
    let fdir = dir.join("final");
    std::fs::create_dir_all(&fdir)?;
    // Invalidate any stale approval before rewriting a previous export.
    let manifest = fdir.join("summary.json");
    if manifest.try_exists()? { std::fs::remove_file(&manifest)?; }
    let out = crate::cmd::write_build(&recipe, opts, &fdir, None, true, false)?;
    if out["anatomy"]["pass"] == false { bail!("required anatomy checks failed on final build"); }
    let glb_path = PathBuf::from(out["glb"].as_str().unwrap());
    let src = Source::from_glb(&glb_path, 0)?;
    let clips = src.clip_names();
    let mp4 = fdir.join("review.mp4");
    let video = if clips.is_empty() { Value::Null } else { render_video(&src, &mp4, &clips, "three_quarter", video_seconds, 30.0, 960, 540, true)? };
    let views = ["side", "front", "three_quarter", "top", "head", "paw"];
    let mut tiles = vec![];
    for v in views { tiles.push((v.to_string(), render_one(&src, v, None, 0.0, &RenderArgs { width: 800, height: 533, ..Default::default() })?)); }
    let lod_count = match &src { Source::Glb { glb, .. } => glb.mesh_nodes().len(), _ => 1 };
    let mut lod_tiles = vec![];
    for l in 0..lod_count {
        let s = Source::from_glb(&glb_path, l)?;
        lod_tiles.push((format!("LOD{l}"), render_one(&s, "three_quarter", None, 0.0, &RenderArgs { width: 800, height: 533, ..Default::default() })?));
    }
    tiles.extend(lod_tiles);
    let sheet = contact_sheet(&tiles, 3, Some(&format!("{} - final review", recipe.name())));
    let sheet_path = fdir.join("contact_sheet.png");
    sheet.save(&sheet_path)?;
    let comparison = crate::project::compare(&state, &src, &fdir, &clips)?;
    std::fs::copy(&rp, fdir.join("recipe.json"))?;
    let summary = json!({
        "standardComparison": comparison, "standardNote": standard_note(&state),
        "recipe": rp, "build": out, "video": video, "contactSheet": sheet_path.display().to_string(),
        "brief": state["brief"], "references": state["references"],
        "humanGate": "All five gates must pass. Show the user review.mp4, contact_sheet.png and the GLB with the brief and references, stating every unresolved finding and warning flag plainly; they approve or send it back.",
    });
    std::fs::write(fdir.join("summary.json"), crate::jsfmt::pretty(&summary) + "\n")?;
    let _ = j::s(&summary, "recipe");
    Ok(summary)
}
