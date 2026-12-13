//! Command dispatcher shared by the CLI and the MCP server: argv in, JSON out.
use crate::render::{render_video, render_views, RenderArgs, Source};
use crate::{ops, run, BuildOptions};
use anyhow::{anyhow, bail, Context, Result};
use gb_core::{json, math::round_dp, Recipe};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage: globberator <command> [args]

  rig inspect RECIPE --out DIR [--joints a,b] [--top 4]
  rig fit RECIPE --spec FIT.json --out DIR
  rig edit RECIPE --mode construct|pivot --bone NAME --delta x,y,z [--mirror] --out NEXT.json
  rig pose RECIPE --spec POSES.json --out DIR
  rig optimize RECIPE --preserve-shape --out DIR [--joints a,b] [--rounds 1]
  anatomy validate RECIPE [--views side,front,top]
  reference measure --spec MEASURE.json
  reference list|use NAME|promote NAME --dir RUN [--project DIR]
  preset list [--project DIR]
  preset derive KIND ID [--recipe FILE] [--out FILE] [--project DIR]
  preset apply RECIPE PRESET --out FILE [--uid UID]
  inspect RECIPE --out DIR [--clips a,b] [--top 4]
  study RECIPE --spec STUDY.json --out DIR [--draft]
  optimize RECIPE --spec SPEC.json --out DIR
  new --out RECIPE.json [--name NAME] [--template quadruped|blank]
  search TERM [--category C] [--host H] [--limit N]
  describe --part ID | --generators | --skin | --motion RECIPE.json | RECIPE.json
  animations list RECIPE.json [--type BODY_PLAN]     library studies that fit this rig, with status
  animations bake RECIPE.json --entry ID [--entry ID...] --out DIR
  surface RECIPE.json X Y Z
  attach RECIPE.json SHAPE.json --out NEXT.json [--uid UID]
         [--u U --theta DEG --depth D | --bind A,B,T --theta DEG --depth D | --on PART_UID | --on-limb LIMB_UID]
  apply RECIPE.json OPS.json --out NEXT.json   ops: set, scale, add, remove, rename; keep a part's uid when
                                       you revise it, so the parts mounted on it keep their host
  build RECIPE.json --out DIR [--name N] [--no-anim] [--clips a,b] [--root-motion] [--dense]
        [--lods 20000,8000,3000] [--texture 1024] [--voxel V] [--smoothing N] [--textures] [--check]
  check RECIPE.json [--out DIR]        build, then the five hard gates, flags + diagnostics
  render RECIPE.json --out DIR [--views side,front,...] [--size 1200x800] [--clip NAME --frames 8]
         [--bone NAME (weight heat map)] [--wire] [--voxel V]
  render --glb FILE.glb --out DIR [--lod N] [...]
  rom RECIPE.json --out DIR [--joints BONE,...] [--top 8] [--voxel V]
                                       every joint bent, side-bent and twisted alone: volume kept, strips
  video RECIPE.json|--glb FILE.glb --out FILE.mp4 [--clips a,b] [--view side] [--seconds 3] [--fps 30] [--size 960x540] [--no-label]
  run init DIR --recipe RECIPE.json [--brief TEXT] [--reference IMG.png]... [--ratios REF_RATIOS.json] [--project DIR] [--standard NAME|none]
  run candidate DIR RECIPE.json --note TEXT [--rig-only] [--views a,b] [--clips walk,run] [--ref-view side]
  run accept DIR [--id N] [--note TEXT]  |  run reject DIR [--id N] [--note TEXT]
  run status DIR  |  run finish DIR [--texture 1024] [--seconds 3]
  mcp                                  MCP server over stdio

views: side front three_quarter top rear head paw paw_side low_side part:UID joint:BONE";

#[derive(Default, Debug)]
pub struct Args { pub pos: Vec<String>, pub kv: BTreeMap<String, Vec<String>>, pub flags: Vec<String> }

impl Args {
    pub fn parse(argv: &[String]) -> Self {
        let mut a = Args::default();
        let mut i = 0;
        while i < argv.len() {
            let s = &argv[i];
            if let Some(k) = s.strip_prefix("--") {
                // A following token is a value unless it is another flag (negative numbers are values).
                match argv.get(i + 1) {
                    Some(n) if !n.starts_with("--") => { a.kv.entry(k.into()).or_default().push(n.clone()); i += 2; }
                    _ => { a.flags.push(k.into()); i += 1; }
                }
            } else { a.pos.push(s.clone()); i += 1; }
        }
        a
    }
    pub fn get(&self, k: &str) -> Option<&str> { self.kv.get(k).and_then(|v| v.last()).map(String::as_str) }
    pub fn all(&self, k: &str) -> Vec<String> { self.kv.get(k).cloned().unwrap_or_default() }
    pub fn flag(&self, k: &str) -> bool { self.flags.iter().any(|f| f == k) }
    pub fn num(&self, k: &str) -> Result<Option<f64>> { self.get(k).map(|v| v.parse::<f64>().map_err(|_| anyhow!("--{k} needs a number, got {v}"))).transpose() }
    pub fn list(&self, k: &str) -> Option<Vec<String>> { self.get(k).map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()) }
    fn size(&self, d: (usize, usize)) -> Result<(usize, usize)> {
        match self.get("size") {
            Some(s) => { let p: Vec<&str> = s.split('x').collect(); if p.len() != 2 { bail!("--size WxH"); } Ok((p[0].parse()?, p[1].parse()?)) }
            None => Ok(d),
        }
    }
}

fn need(cond: bool, msg: &str) -> Result<()> { if cond { Ok(()) } else { bail!("{msg}") } }
fn read_json(p: &str) -> Result<Value> { Ok(serde_json::from_str(&std::fs::read_to_string(p).with_context(|| p.to_string())?).with_context(|| format!("{p} is not valid JSON"))?) }
fn write_recipe(p: &str, v: &Value) -> Result<()> {
    if let Some(d) = Path::new(p).parent() { if !d.as_os_str().is_empty() { std::fs::create_dir_all(d)?; } }
    std::fs::write(p, crate::jsfmt::pretty(v) + "\n")?;
    Ok(())
}

pub fn build_options(a: &Args) -> Result<BuildOptions> {
    let mut o = BuildOptions::default();
    o.anim = !a.flag("no-anim");
    o.dense = a.flag("dense");
    o.root_motion = a.flag("root-motion");
    o.voxel = a.num("voxel")?;
    o.smoothing = a.num("smoothing")?.map(|v| v as usize);
    o.clips = a.list("clips");
    if let Some(l) = a.list("lods") { o.triangles = l.iter().map(|s| s.parse()).collect::<Result<_, _>>()?; }
    if let Some(t) = a.num("texture")? { o.texture = t as usize; }
    if let Some(r) = a.num("ao-rays")? { o.ao_rays = r as usize; }
    Ok(o)
}

pub fn base_name(recipe: &Recipe) -> String {
    let mut s = String::new();
    let mut us = false;
    for c in recipe.name().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() { s.push(c); us = false; } else if !us { s.push('_'); us = true; }
    }
    s
}

/// Build and write GLB + sidecar + report (+ textures); optionally run the gates.
pub fn write_build(recipe: &Recipe, opts: &BuildOptions, out: &Path, name: Option<&str>, check: bool, textures: bool) -> Result<Value> {
    let res = crate::build_asset(recipe, opts)?;
    let base = name.map(String::from).unwrap_or_else(|| base_name(recipe));
    std::fs::create_dir_all(out)?;
    let glb_path = out.join(format!("{base}.glb"));
    std::fs::write(&glb_path, &res.glb)?;
    std::fs::write(out.join(format!("{base}.asset.json")), crate::jsfmt::pretty(&res.sidecar) + "\n")?;
    let mut report = res.report.clone();
    report["glb"] = json!(format!("{base}.glb"));
    let mut summary = json!({
        "glb": glb_path.display().to_string(),
        "lods": res.sidecar["lods"].as_array().unwrap().iter().map(|l| l["triangles"].clone()).collect::<Vec<_>>(),
        "bones": res.sidecar["skeleton"]["bones"],
        "clips": res.sidecar["clips"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v["speed"].clone())).collect::<serde_json::Map<_, _>>(),
        "metersPerUnit": res.sidecar["metersPerUnit"],
        "validation": {"errors": res.report["validation"]["errors"], "warnings": res.report["validation"]["warnings"]},
        "missingClips": res.report["exportChecks"]["missingClips"],
        "seconds": res.report["timings"]["build"].as_f64().unwrap_or(0.0) / 1000.0,
    });
    if let Some(v) = report.get("anatomy") { summary["anatomy"] = v.clone(); }
    if check {
        let again = crate::build_asset(recipe, opts)?;
        let gates = crate::gates::check(&res.glb, recipe, &res.report["validation"], Some(&again.glb))?;
        let mut diag = crate::gates::diagnostics(&res.report);
        let t = std::time::Instant::now();
        diag["restFusion"] = crate::diag::rest_fusion_scaled(&res.asset, &crate::diag::appendages(recipe, &res.asset), res.report["metersPerUnit"].as_f64().unwrap_or(1.0));
        diag["deformation"] = crate::diag::deformation(&res.asset, &res.clips, 6);
        let voxel = res.asset.report["voxel"].as_f64().unwrap_or(0.0) * res.sidecar["metersPerUnit"].as_f64().unwrap_or(1.0);
        diag["clipping"] = crate::diag::clipping(&res.asset, &res.clips, 15.0, 6, voxel);
        // Flags: quality findings to review, warnings first.
        if let Some(v) = report.get("anatomy") { diag["anatomy"] = v.clone(); }
        diag["rom"] = res.report["rom"].clone();
        let mut flags = crate::gates::rest_flags(&diag["restFusion"]);
        flags.extend(crate::gates::rom_flags(&diag["rom"]));
        flags.extend(crate::gates::clipping_flags(&diag["clipping"]));
        let strain: Vec<_> = crate::strain::find(&res.asset, &res.clips).into_iter().map(|f| f.flag).collect();
        diag["deformation"]["events"] = json!(strain);
        flags.extend(strain);
        flags.sort_by_key(|f| f["severity"] != "warning");
        diag["lodSilhouettes"] = crate::diag::lod_silhouettes(&res.lods);
        diag["proportions"] = crate::diag::proportions(&res.asset);
        diag["thinFeatures"] = res.asset.report["thinFeatures"].clone();
        diag["partFits"] = res.asset.report["partFits"].clone();
        diag["motionFit"] = crate::diag::motion_fit(&res.asset, recipe, &res.clips);
        diag["seconds"] = json!(gb_core::math::round_dp(t.elapsed().as_secs_f64(), 2));
        report["gates"] = gates.clone();
        report["diagnostics"] = diag;
        report["flags"] = json!(flags);
        summary["gates"] = json!({"pass": gates["pass"], "failed": gates["gates"].as_array().unwrap().iter().filter(|g| g["pass"] != true).map(|g| g["gate"].clone()).collect::<Vec<_>>()});
        summary["flags"] = report["flags"].clone();
    }
    std::fs::write(out.join(format!("{base}.report.json")), crate::jsfmt::pretty(&report) + "\n")?;
    if textures {
        for (n, png) in &res.textures { std::fs::write(out.join(n), png)?; }
        summary["textures"] = json!(res.textures.keys().collect::<Vec<_>>());
    }
    summary["report"] = json!(out.join(format!("{base}.report.json")).display().to_string());
    Ok(summary)
}

fn source(a: &Args, with_clips: bool) -> Result<Source> {
    match a.get("glb") {
        Some(g) => Source::from_glb(Path::new(g), a.num("lod")?.unwrap_or(0.0) as usize),
        None => {
            need(a.pos.len() == 1, "needs RECIPE.json or --glb FILE.glb")?;
            Source::from_recipe(&Recipe::load(Path::new(&a.pos[0]))?, a.num("voxel")?, with_clips)
        }
    }
}

pub fn dispatch(argv: &[String]) -> Result<Value> {
    let (cmd, rest) = argv.split_first().ok_or_else(|| anyhow!("{USAGE}"))?;
    let a = Args::parse(rest);
    match cmd.as_str() {
        "rig" => {
            need(
                a.pos.len() == 2,
                "rig inspect|fit|edit|pose|optimize RECIPE --out PATH",
            )?;
            let recipe = Recipe::load(Path::new(&a.pos[1]))?;
            let out = Path::new(a.get("out").context("rig needs --out PATH")?);
            match a.pos[0].as_str() {
                "inspect" => crate::rig_inspect::inspect(
                    &recipe,
                    out,
                    a.list("joints"),
                    a.get("top")
                        .unwrap_or("4")
                        .parse()
                        .context("expected integer --top")?,
                ),
                "fit" => crate::rig_fit::fit(
                    &recipe, Path::new(a.get("spec").context("rig fit needs --spec FIT.json")?), out,
                ),
                "pose" => crate::rig_pose::pose(
                    &recipe,
                    &read_json(a.get("spec").context("rig pose needs --spec POSES.json")?)?,
                    out,
                ),
                "edit" => {
                    let delta = a
                        .get("delta")
                        .context("rig edit needs --delta x,y,z")?
                        .split(',')
                        .map(|x| x.trim().parse::<f64>())
                        .collect::<Result<Vec<_>, _>>()?;
                    let delta = delta
                        .try_into()
                        .map_err(|_| anyhow!("expected --delta x,y,z"))?;
                    crate::rig_edit::edit(
                        &recipe,
                        a.get("mode")
                            .context("expected --mode construct or pivot")?,
                        a.get("bone").context("expected --bone NAME")?,
                        delta,
                        a.flag("mirror"),
                        out,
                    )
                }
                "optimize" => {
                    need(
                        a.get("preserve-shape").is_none(),
                        "--preserve-shape takes no value. Shape preservation is always on",
                    )?;
                    crate::rig_optimize::optimize(
                        &recipe,
                        out,
                        a.list("joints"),
                        a.get("rounds")
                            .unwrap_or("1")
                            .parse()
                            .context("expected integer --rounds")?,
                    )
                }
                _ => bail!("unknown rig operation, use inspect, fit, edit, pose or optimize"),
            }
        }

        "inspect" => {
            need(a.pos.len() == 1, "inspect needs RECIPE")?;
            let recipe = Recipe::load(Path::new(&a.pos[0]))?;
            let top = a
                .get("top")
                .unwrap_or("4")
                .parse::<usize>()
                .context("--top needs an integer")?;
            crate::inspect::inspect(
                &recipe,
                Path::new(a.get("out").context("inspect needs --out DIR")?),
                a.list("clips"),
                top,
            )
        }
        "preset" => {
            if a.pos == ["list"] {
                let dir = crate::project::folder(a.get("project"))?.join("presets");
                let mut files = vec![];
                for entry in std::fs::read_dir(&dir)? {
                    let path = entry?.path();
                    if path.is_file() && path.extension().is_some_and(|e| e == "json") {
                        files.push(path);
                    }
                }
                files.sort();
                return Ok(json!({"folder":dir,"presets":files}));
            }
            need(
                a.pos.len() == 3,
                "preset derive KIND ID or preset apply RECIPE PRESET --out FILE",
            )?;
            match a.pos[0].as_str() {
                "derive" => {
                    let (kind, id) = (&a.pos[1], &a.pos[2]);
                    let recipe = a
                        .get("recipe")
                        .map(|p| Recipe::load(Path::new(p)))
                        .transpose()?;
                    let out = match a.get("out") {
                        Some(path) => PathBuf::from(path),
                        None => {
                            crate::project::check_name(kind)?;
                            crate::project::check_name(id)?;
                            crate::project::folder(a.get("project"))?
                                .join("presets")
                                .join(format!("{kind}-{id}.json"))
                        }
                    };
                    crate::presets::derive(kind, id, recipe.as_ref(), &out)
                }
                "apply" => {
                    let recipe = Recipe::load(Path::new(&a.pos[1]))?;
                    let value =
                        crate::presets::apply(&recipe, &read_json(&a.pos[2])?, a.get("uid"))?;
                    let out = a.get("out").context("preset apply needs --out FILE")?;
                    if let Some(parent) = Path::new(out).parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let mut file = std::fs::File::create_new(out)
                        .context("choose a fresh output recipe path")?;
                    use std::io::Write;
                    writeln!(file, "{}", crate::jsfmt::pretty(&value))?;
                    Ok(json!({"recipe":out}))
                }
                _ => bail!("preset derive or apply"),
            }
        }
        "anatomy" => {
            need(a.pos.len() == 2 && a.pos[0] == "validate", "anatomy validate RECIPE")?;
            crate::anatomy::inspect(&Recipe::load(Path::new(&a.pos[1]))?, a.list("views").unwrap_or_default())
        }
        "reference" if a.pos.first().is_some_and(|x| x == "measure") => {
            let path = a.get("spec").context("reference measure needs --spec MEASURE.json")?;
            let mut spec = read_json(path)?;
            let image = spec["image"].as_str().context("expected image path")?;
            spec["image"] = json!(Path::new(path).parent().unwrap_or(Path::new(".")).join(image));
            crate::silhouette::measure(&spec)
        }
        "reference" => {
            let project = if a.pos.first().is_some_and(|act| act == "promote")
                && a.get("project").is_none()
            {
                let dir = a
                    .get("dir")
                    .context("reference promote NAME needs --dir RUN")?;
                let state = run::status(Path::new(dir))?;
                state["project"]
                    .as_str()
                    .and_then(|p| Path::new(p).parent())
                    .map(Path::to_path_buf)
            } else {
                None
            };
            let root =
                crate::project::folder(a.get("project").or_else(|| project.as_ref()?.to_str()))?;
            match a.pos.first().map(String::as_str) {
                Some("list") => crate::project::list(&root),
                Some("use") if a.pos.len() == 2 => crate::project::select(&root, &a.pos[1]),
                Some("promote") if a.pos.len() == 2 => {
                    let dir = a
                        .get("dir")
                        .context("reference promote NAME needs --dir RUN")?;
                    crate::project::promote(&root, Path::new(dir), &a.pos[1])
                }
                _ => bail!("reference list | use NAME | promote NAME --dir RUN"),
            }
        }
        "study" | "optimize" => {
            need(a.pos.len() == 1, &format!("{cmd} needs RECIPE"))?;
            let recipe = Recipe::load(Path::new(&a.pos[0]))?;
            let file = a.get("spec").with_context(|| format!("{cmd} needs --spec FILE.json"))?;
            let spec = read_json(file)?;
            let out = Path::new(a.get("out").with_context(|| format!("{cmd} needs --out DIR"))?);
            if cmd == "study" {
                crate::study::run(&recipe, &spec, out, a.flag("draft"))
            } else {
                crate::optimize::optimize_from(&recipe, &spec, out, Path::new(file).parent().unwrap_or(Path::new(".")))
            }
        }

        "new" => {
            let out = a.get("out").ok_or_else(|| anyhow!("new needs --out RECIPE.json"))?;
            let t = a.get("template").unwrap_or("quadruped");
            let r = ops::new_recipe(a.get("name").unwrap_or("Creature"), t)?;
            write_recipe(out, &r)?;
            let uids: Vec<Value> = r["limbs"].as_array().unwrap().iter().chain(r["parts"].as_array().unwrap()).map(|x| x["uid"].clone()).collect();
            Ok(json!({"recipe": out, "template": t, "uids": uids}))
        }
        "search" => {
            need(!a.pos.is_empty(), "search needs a TERM")?;
            ops::search_parts(&a.pos.join(" "), a.get("category"), a.get("host"), a.num("limit")?.map(|v| v as usize).unwrap_or(15))
        }
        "describe" => {
            if a.flag("generators") { return Ok(ops::generator_list()); }
            if a.flag("skin") { return Ok(ops::describe_skin()); }
            if let Some(p) = a.get("part") { return ops::describe_part(p); }
            if let Some(r) = a.get("motion") {
                // The animator's view: body plan, gait numbers and the clips this rig can play.
                let recipe = Recipe::load(Path::new(r))?;
                let asset = gb_rig::assemble(&recipe, &Default::default())?;
                let rig = gb_motion::anim::AnimRig::from_asset(&asset, &recipe)?;
                if let Some(clip) = a.get("debug-clip") {
                    let fps = json::f_or(recipe.get("motion"), "fps", 30.0);
                    return Ok(json!({"rig": rig.to_python(), "frames": gb_motion::anim::record::debug_frames(&rig, clip, fps)}));
                }
                let an = gb_motion::anim::Animator::new(rig.clone());
                let limbs: Vec<Value> = an.st.iter().map(|st| { let l = &rig.limbs[st.l]; json!({"limb": l.key, "role": l.role, "side": l.side, "u": round_dp(l.u, 3),
                    "length": round_dp(st.length, 4), "stance": l.stance, "walkOffset": st.walk_offset, "runOffset": st.run_offset, "reach": round_dp(st.reach, 4),
                    "sprawls": gb_motion::anim::animator::sprawls(&st.rest_j, st.side, st.length, gb_motion::anim::animator::SPRAWL_LIMIT)}) }).collect();
                return Ok(json!({"engine": "animator",
                    "clips": an.clips, "variants": ["walk_back", "walk_left", "walk_right", "walk_turn_left", "turn_left_90", "..."],
                    "legs": an.legs.len(), "arms": an.arms.len(), "humanoid": an.humanoid, "locomotion": rig.locomotion,
                    "hub": rig.names[rig.spine[rig.hub]], "legLength": round_dp(an.leg_len, 4), "bodyLength": round_dp(rig.body_len, 4),
                    "standing": {"settle": round_dp(an.stand_settle, 4)},
                    "walk": {"speed": round_dp(an.walk_speed, 4), "frequency": round_dp(an.freq("walk"), 4), "duty": an.duty_of("walk"), "settle": round_dp(an.walk_settle, 4)},
                    "run": {"speed": round_dp(an.run_speed, 4), "frequency": round_dp(an.freq("run"), 4), "duty": an.duty_of("run"), "settle": round_dp(an.run_settle, 4)},
                    "limbs": limbs, "dynamics": gb_motion::dynamic_chains(&asset, &recipe, &gb_motion::Poser::new(&asset))?.iter().map(|c| json!({"chain": c.name, "params": c.params.to_json()})).collect::<Vec<_>>(),
                    "authoring": motion_authoring()}));
            }
            need(a.pos.len() == 1, "describe needs --part ID, --generators or RECIPE.json")?;
            ops::describe_recipe(&Recipe::from_value(read_json(&a.pos[0])?)?)
        }
        "animations" => {
            let sub = a.pos.first().map(String::as_str).unwrap_or("");
            need(a.pos.len() == 2, "animations needs list|bake RECIPE.json")?;
            let recipe = Recipe::load(Path::new(&a.pos[1]))?;
            match sub {
                "list" => crate::animations::list(&recipe, a.get("type")),
                "bake" => {
                    let out = a.get("out").ok_or_else(|| anyhow!("animations bake needs --out DIR"))?;
                    crate::animations::bake(&recipe, &a.all("entry"), Path::new(out))
                }
                _ => bail!("animations needs list or bake"),
            }
        }
        "surface" => {
            need(a.pos.len() == 4, "surface needs RECIPE.json X Y Z")?;
            let p: Vec<f64> = a.pos[1..].iter().map(|s| s.parse::<f64>()).collect::<Result<_, _>>()?;
            ops::surface_point(&Recipe::from_value(read_json(&a.pos[0])?)?, [p[0], p[1], p[2]])
        }
        "attach" => {
            need(a.pos.len() == 2 && a.get("out").is_some(), "attach needs RECIPE.json SHAPE.json --out NEXT.json")?;
            let bind = a.get("bind").map(|b| { let p: Vec<&str> = b.split(',').collect(); json!([p[0], p.get(1).copied().unwrap_or(""), p.get(2).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0)]) });
            let w = ops::Where { uid: a.get("uid").map(String::from), u: a.num("u")?, theta: a.num("theta")?, depth: a.num("depth")?, bind, on: a.get("on").map(String::from), on_limb: a.get("on-limb").map(String::from) };
            let (r, change) = ops::attach_item(&read_json(&a.pos[0])?, &read_json(&a.pos[1])?, &w)?;
            let out = a.get("out").unwrap();
            write_recipe(out, &r)?;
            let mut v = json!({"recipe": out});
            for (k, x) in change.as_object().unwrap() { v[k] = x.clone(); }
            Ok(v)
        }
        "apply" => {
            need(a.pos.len() == 2 && a.get("out").is_some(), "apply needs RECIPE.json OPS.json --out NEXT.json")?;
            let ops_v = read_json(&a.pos[1])?;
            let list = match &ops_v { Value::Array(x) => x.clone(), o => o["ops"].as_array().cloned().unwrap_or_default() };
            let (r, changes) = ops::apply_ops(&read_json(&a.pos[0])?, &list)?;
            let out = a.get("out").unwrap();
            write_recipe(out, &r)?;
            Ok(json!({"recipe": out, "changes": changes}))
        }
        "build" | "check" => {
            need(a.pos.len() == 1, &format!("{cmd} needs RECIPE.json"))?;
            let out = match (cmd.as_str(), a.get("out")) { (_, Some(o)) => PathBuf::from(o), ("check", None) => std::env::temp_dir().join("globberator-check"), _ => bail!("build needs --out DIR") };
            let recipe = Recipe::load(Path::new(&a.pos[0]))?;
            let opts = build_options(&a)?;
            let v = write_build(&recipe, &opts, &out, a.get("name"), cmd == "check" || a.flag("check"), a.flag("textures"))?;
            if cmd == "check" {
                let report: Value = read_json(v["report"].as_str().unwrap())?;
                return Ok(json!({"pass": report["gates"]["pass"], "gates": report["gates"]["gates"], "flags": report["flags"], "diagnostics": report["diagnostics"], "glb": v["glb"]}));
            }
            Ok(v)
        }
        "render" => {
            let out = a.get("out").ok_or_else(|| anyhow!("render needs --out DIR"))?;
            let src = source(&a, a.get("clip").is_some())?;
            let (w, h) = a.size((1200, 800))?;
            let mut ra = RenderArgs { width: w, height: h, clip: a.get("clip").map(String::from), heat_bone: a.get("bone").map(String::from), wire: a.flag("wire"), ..Default::default() };
            if let Some(v) = a.list("views") { ra.views = v; }
            if let Some(f) = a.num("frames")? { ra.frames = f as usize; }
            let prefix = a.get("lod").map(|l| format!("lod{l}_")).unwrap_or_default();
            render_views(&src, Path::new(out), &ra, &prefix)
        }
        "rom" => {
            need(a.pos.len() == 1, "rom needs RECIPE.json")?;
            let out = PathBuf::from(a.get("out").ok_or_else(|| anyhow!("rom needs --out DIR"))?);
            let recipe = Recipe::load(Path::new(&a.pos[0]))?;
            let src = Source::from_recipe(&recipe, a.num("voxel")?, false)?;
            let top = a.num("top")?.unwrap_or(8.0) as usize;
            crate::rom::render(src, &recipe, &out, a.list("joints"), top)
        }
        "video" => {
            let out = a.get("out").ok_or_else(|| anyhow!("video needs --out FILE.mp4"))?;
            let src = source(&a, true)?;
            let clips = a.list("clips").unwrap_or_else(|| src.clip_names());
            if clips.is_empty() { bail!("no clips to record"); }
            let (w, h) = a.size((960, 540))?;
            render_video(&src, Path::new(out), &clips, a.get("view").unwrap_or("side"), a.num("seconds")?.unwrap_or(3.0), a.num("fps")?.unwrap_or(30.0), w, h, !a.flag("no-label"))
        }
        "run" => {
            need(a.pos.len() >= 2, "run needs init|candidate|accept|reject|status|finish DIR")?;
            let dir = Path::new(&a.pos[1]);
            match a.pos[0].as_str() {
                "init" => run::init_project(dir, Path::new(a.get("recipe").ok_or_else(|| anyhow!("run init needs --recipe RECIPE.json"))?), a.get("brief"), &a.all("reference"), a.get("ratios").map(Path::new), &crate::project::folder(a.get("project"))?, a.get("standard")),
                "candidate" => {
                    need(a.pos.len() == 3, "run candidate needs DIR RECIPE.json --note TEXT")?;
                    let note = a.get("note").ok_or_else(|| anyhow!("run candidate needs --note \"what changed and why\""))?;
                    run::candidate_with_motion(dir, Path::new(&a.pos[2]), !a.flag("rig-only"), &run::CandidateArgs {
                        note, views: a.list("views").unwrap_or_else(|| ["side", "front", "three_quarter", "head", "paw"].map(String::from).to_vec()),
                        clips: a.list("clips").unwrap_or_default(), ref_view: a.get("ref-view").map(String::from),
                    })
                }
                "accept" => run::accept(dir, a.get("id"), a.get("note")),
                "reject" => run::reject(dir, a.get("id"), a.get("note")),
                "status" => run::status(dir),
                "finish" => run::finish(dir, &build_options(&a)?, a.num("seconds")?.unwrap_or(3.0)),
                other => bail!("unknown run step {other}"),
            }
        }
        "help" | "--help" => Ok(json!({"usage": USAGE})),
        other => bail!("unknown command \"{other}\"\n\n{USAGE}"),
    }
}

/// How to choose, restyle and author clips: shown with `describe --motion`, where it is used.
fn motion_authoring() -> Value {
    json!({
        "rig": "Clips come from the rig: limbs whose role contains leg plan footprints and swing between them; arms counter-swing; motion.locomotion crawl slithers a legless body; axial_lateral, axial_vertical and paddling swim; flight flaps wing limbs or prims parts with cap flap; pulse pulses a bell. Parts animate by params.cap (look, flop, flap, sway, paddle). Actions (roar, wave, hop, reach, landing, startle, scan, walk_halt, takeoff, coil ...) appear in clips only when the anatomy supports them. trot, gallop and sniff come from the quadruped engine on fore+hind bodies.",
        "include": "motion.include picks clips (default every clip above). Directional and turning variants are requested by name (walk_left, run_back_right, walk_turn_left, turn_left_90). Declare the clips the asset needs in expectations.clips; any the rig can't play are listed in diagnostics.motionFit.missing.",
        "style": "motion.style, or per clip: stride, lift, frequency, bob (multipliers), settle (extra crouch while moving), standSettle (standing drop override; both in leg lengths), headSweep and tailWag (multipliers; 0 disables), duty {walk, run}, offsets per limb uid or key ({fore: 0} puts both fore limbs in phase).",
        "restyle": "motion.clips.NAME = {base: walk, style: {...}, overlay: {TRACK: [[phase, value], ...]}}: a restyled loop, overlay tracks over each stride (phase 0..1).",
        "quadruped": "motion.clips.bound = {base: gallop, period: 0.5}: name a trot, gallop or sniff variant; put quadruped controls directly on the clip.",
        "action": "motion.clips.NAME = {tracks: {TRACK: [[seconds, value], ...]}, length: 1.6, loop: false, from: idle}: a new action; from a gait plays it over that gait.",
        "tracks": "body_pitch, body_roll (degrees), body_lift (leg lengths), spine_arch (a hump), spine_bend (a C curve), spine_twist (about the spine; the head turns back), tail_lift (degrees), and crouch, jump, head_pitch, head_yaw, head_tilt, mouth, arms_up, flap, wave, reach, shake, coil. arms_up and reach move every arm. An unknown track is an error.",
        "bone channels": "bone:NAME.rotation (degrees) or bone:NAME.translation (recipe units), [t,x,y,z] rows or {keys,chain,delay}. See docs/motion-controls.md.",
        "limb channels": "Ground legs accept swivel only. Use direct bone controls on wings, tails, flight, swimming and regrip. KEY.channel drives one side (arm_R), UID.channel both, mirrored. KEY.hand [t, x, y, z]: the hand from the limb root in limb lengths, body frame (x outward, y up, z forward), reached by IK. KEY.weight 0..1 blends it with the stock pose. KEY.swivel turns the elbow or knee about the root-to-hand line (degrees, positive outward). KEY.hand_pitch, hand_yaw, hand_roll turn the end bone. The IK turns the shortest way between keys: add a key where the hand must travel around the body or head.",
        "check": "Authored clips are baked, gated and flagged like native ones. Planted feet that slide in an authored clip usually mean the overlay lifts or tilts the body further than the legs reach. diagnostics.motionFit flags stock gaits that don't suit the body (paddle-tipped legs, a long body on short legs, a biped gait on forelimbs) with the fix: author the clip rather than ship the stock one. Look at the strips of every clip you change.",
    })
}
