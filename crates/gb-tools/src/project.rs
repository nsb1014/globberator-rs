//! Local standards are snapshots of explicitly approved exports. A run pins
//! its selection at init so switching standards cannot change a review midway.
use crate::render::{render_one, RenderArgs, Source};
use anyhow::{ensure, Context, Result};
use gb_render::contact_sheet;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn folder(project: Option<&str>) -> Result<PathBuf> {
    let root = project
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("GLOBBERATOR_PROJECT").map(PathBuf::from))
        .unwrap_or(std::env::current_dir()?);
    let dir = root.join(".globberator");
    fs::create_dir_all(&dir)?;
    // Keep outputs private in downstream projects too. Never replace a user's rules.
    match fs::File::create_new(dir.join(".gitignore")) {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(b"*\n")?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    for sub in ["references", "presets"] {
        fs::create_dir_all(dir.join(sub))?;
    }
    Ok(dir.canonicalize()?)
}

fn read(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).with_context(|| path.display().to_string())?)
        .with_context(|| path.display().to_string())
}

pub fn check_name(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && !id.starts_with('.')
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)),
        "use a name with letters, digits, hyphens, underscores or internal dots"
    );
    Ok(())
}

pub fn selected(root: &Path, requested: Option<&str>) -> Result<Option<PathBuf>> {
    let id = match requested {
        Some(n) => n.to_string(),
        None => match fs::read_to_string(root.join("active")) {
            Ok(s) => s.trim().to_string(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        },
    };
    if id == "none" {
        return Ok(None);
    }
    check_name(&id)?;
    let dir = root.join("references").join(&id);
    ensure!(
        dir.join("standard.json").is_file() && dir.join("asset.glb").is_file(),
        "unknown or incomplete project reference {id}"
    );
    Ok(Some(dir))
}

pub fn list(root: &Path) -> Result<Value> {
    let mut names = vec![];
    for e in fs::read_dir(root.join("references"))? {
        let p = e?.path();
        if p.join("standard.json").is_file() {
            names.push(p);
        }
    }
    names.sort();
    match selected(root, None) {
        Ok(active) => Ok(json!({"folder":root,"references":names,"active":active})),
        Err(err) => {
            Ok(json!({"folder":root,"references":names,"active":null,"warning":err.to_string()}))
        }
    }
}

pub fn select(root: &Path, id: &str) -> Result<Value> {
    let dir = selected(root, Some(id))?;
    fs::write(root.join("active"), id)?;
    Ok(json!({"active":dir,"contactSheet":dir.as_ref().map(|p|p.join("contact_sheet.png"))}))
}

pub fn promote(root: &Path, run: &Path, id: &str) -> Result<Value> {
    check_name(id)?;
    ensure!(id != "none", "none is reserved to disable comparisons");
    let src = run.join("final");
    let summary = read(&src.join("summary.json"))?;
    let build = &summary["build"];
    ensure!(build["anatomy"]["pass"] != false, "anatomy checks failed");
    ensure!(
        build["gates"]["pass"] == true,
        "finish a passing run before promotion"
    );
    let recipe = gb_core::Recipe::load(&src.join("recipe.json"))
        .context("run finish again to snapshot the exported recipe")?;
    let base = crate::cmd::base_name(&recipe);
    let glb = src.join(format!("{base}.glb"));
    let report = src.join(format!("{base}.report.json"));
    ensure!(
        read(&report)?["gates"]["pass"] == true,
        "export failed hard gates"
    );
    let dst = root.join("references").join(id);
    fs::create_dir(&dst)
        .context("choose a fresh standard name, existing references are preserved")?;
    // Publish the manifest last. Incomplete snapshots are never selected.
    let result = (|| -> Result<()> {
        fs::copy(glb, dst.join("asset.glb"))?;
        fs::copy(report, dst.join("report.json"))?;
        fs::copy(
            src.join(format!("{base}.asset.json")),
            dst.join("asset.json"),
        )?;
        for f in ["recipe.json", "contact_sheet.png"] {
            fs::copy(src.join(f), dst.join(f))?;
        }
        if summary["video"].is_object() {
            fs::copy(src.join("review.mp4"), dst.join("review.mp4"))?;
        }
        fs::write(
            dst.join("standard.json"),
            serde_json::to_vec_pretty(&json!({
                "name":id,"brief":summary["brief"],"clips":build["clips"],"flags":build["flags"]
            }))?,
        )?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = fs::remove_dir_all(&dst);
        return Err(err);
    }
    select(root, id)
}

pub fn compare(state: &Value, src: &Source, out: &Path, clips: &[String]) -> Result<Value> {
    let Some(dir) = state["standard"].as_str() else {
        return Ok(Value::Null);
    };
    let reference = Source::from_glb(&Path::new(dir).join("asset.glb"), 0)?;
    let args = RenderArgs {
        width: 480,
        height: 320,
        ..Default::default()
    };
    let mut missing = vec![];
    let mut strips = vec![];
    let reference_names = reference.clip_names();
    let current_names = src.clip_names();
    let absent: Vec<_> = reference_names
        .iter()
        .filter(|c| !current_names.contains(c))
        .collect();
    let mut pairs = vec![];
    for view in ["side", "front", "three_quarter"] {
        for (label, subject) in [("standard", &reference), ("current", src)] {
            pairs.push((
                format!("{label} {view}"),
                render_one(subject, view, None, 0., &args)?,
            ));
        }
    }
    let path = out.join("standard_comparison.png");
    contact_sheet(&pairs, 2, Some("Project standard / current")).save(&path)?;
    for (index, clip) in clips.iter().enumerate() {
        if !reference_names.contains(clip) || !current_names.contains(clip) {
            missing.push(clip);
            continue;
        }
        pairs.clear();
        for i in 0..=4 {
            let phase = i as f64 / 4.;
            for (label, subject) in [("standard", &reference), ("current", src)] {
                let t = subject.duration(clip)? * phase;
                pairs.push((
                    format!("{label} {phase:.2}"),
                    render_one(subject, "side", Some(clip), t, &args)?,
                ));
            }
        }
        let strip = out.join(format!("standard_clip_{index:03}.png"));
        contact_sheet(&pairs, 2, Some(clip)).save(&strip)?;
        strips.push(json!({"clip":clip,"file":strip}));
    }
    Ok(
        json!({"reference":dir,"contactSheet":path,"strips":strips,"unmatchedClips":missing,"standardOnly":absent}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_standards_are_explicit_isolated_and_write_once() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "gb-standards-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let root = folder(dir.to_str())?;
        let other = folder(dir.join("other").to_str())?;
        assert!(root.join("presets").is_dir());
        assert_eq!(fs::read_to_string(root.join(".gitignore"))?, "*\n");
        assert!(selected(&root, None)?.is_none());
        let seed = dir.join("seed.json");
        fs::write(&seed, serde_json::to_vec(&crate::ops::new_recipe("test", "quadruped")?)?)?;
        let init = |name: &str, reference: Option<&str>| {
            crate::run::init_project(&dir.join(name), &seed, None, &[], None, &root, reference)
        };
        let fresh = init("fresh", None)?;
        assert_eq!(fresh["standardStatus"], "missing");
        assert!(fresh["standardNote"].as_str().unwrap().contains("reference promote"));
        let disabled = init("disabled", Some("none"))?;
        assert_eq!(disabled["standardStatus"], "disabled");
        assert!(disabled["standardNote"].is_null());
        let src = dir.join("final");
        fs::create_dir(&src)?;
        let recipe = crate::ops::new_recipe("test", "quadruped")?;
        fs::write(src.join("recipe.json"), serde_json::to_vec(&recipe)?)?;
        fs::write(
            src.join("summary.json"),
            r#"{"build":{"gates":{"pass":false}}}"#,
        )?;
        assert!(promote(&root, &dir, "draft").is_err());
        fs::write(
            src.join("summary.json"),
            r#"{"build":{"gates":{"pass":true}}}"#,
        )?;
        fs::write(src.join("test.report.json"), r#"{"gates":{"pass":true}}"#)?;
        assert!(promote(&root, &dir, "v1").is_err());
        assert!(!root.join("references/v1").exists());
        for name in ["test.glb", "test.asset.json", "contact_sheet.png"] {
            fs::write(src.join(name), "snapshot")?;
        }
        assert!(promote(&root, &dir, "../bad").is_err());
        promote(&root, &dir, "v1")?;
        let pinned = selected(&root, None)?.unwrap();
        let ready = init("ready", None)?;
        assert_eq!(ready["standardStatus"], "pinned");
        assert_eq!(ready["standard"], json!(pinned));
        assert!(ready["standardNote"].is_null());
        fs::write(src.join("test.glb"), "new")?;
        assert!(promote(&root, &dir, "v1").is_err());
        assert_eq!(fs::read_to_string(pinned.join("asset.glb"))?, "snapshot");
        assert!(selected(&other, None)?.is_none());
        assert!(select(&other, "v1").is_err());
        select(&root, "none")?;
        assert!(selected(&root, None)?.is_none());
        assert_eq!(selected(&root, Some("v1"))?, Some(pinned));
        assert_eq!(list(&root)?["references"].as_array().unwrap().len(), 1);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
