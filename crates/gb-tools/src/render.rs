//! Review renders and video, for a recipe or an exported GLB (any LOD).
use rayon::prelude::*;
use anyhow::{anyhow, Result};
use gb_core::Recipe;
use gb_motion::Clip;
use gb_render::{camera_for, contact_sheet, render, scene::GlbAsset, video, Image, Options, Scene};
use gb_rig::Asset;
use serde_json::{json, Value};
use std::path::Path;

/// What to render: a recipe build (asset + clips) or a GLB file.
pub enum Source { Asset { asset: Asset, clips: Vec<Clip> }, Glb { glb: GlbAsset, lod: usize, textures: bool } }

impl Source {
    pub fn from_recipe(recipe: &Recipe, voxel: Option<f64>, with_clips: bool) -> Result<Self> {
        let asset = gb_rig::assemble(recipe, &gb_rig::AssembleOptions { voxel, ..Default::default() })?;
        let clips = if with_clips { gb_motion::build_clips(&asset, recipe, None)? } else { vec![] };
        Ok(Source::Asset { asset, clips })
    }
    pub fn from_glb(path: &Path, lod: usize) -> Result<Self> {
        Ok(Source::Glb { glb: GlbAsset::load(&std::fs::read(path)?)?, lod, textures: true })
    }
    pub fn clip_names(&self) -> Vec<String> {
        match self { Source::Asset { clips, .. } => clips.iter().map(|c| c.name.clone()).collect(), Source::Glb { glb, .. } => glb.animation_names() }
    }
    pub fn duration(&self, clip: &str) -> Result<f64> {
        match self {
            Source::Asset { clips, .. } => clips.iter().find(|c| c.name == clip).map(|c| c.duration).ok_or_else(|| anyhow!("no clip {clip}; have {:?}", self.clip_names())),
            Source::Glb { glb, .. } => glb.animation_duration(clip).ok_or_else(|| anyhow!("no clip {clip}; have {:?}", self.clip_names())),
        }
    }
    pub fn scene(&self, clip: Option<&str>, t: f64, heat_bone: Option<&str>) -> Result<Scene> {
        match self {
            Source::Asset { asset, clips } => {
                let c = match clip { Some(n) => Some(clips.iter().find(|c| c.name == n).ok_or_else(|| anyhow!("no clip {n}"))?), None => None };
                gb_render::from_asset(asset, c, t, heat_bone)
            }
            Source::Glb { glb, lod, textures } => glb.scene(*lod, clip, t, *textures),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderArgs { pub views: Vec<String>, pub width: usize, pub height: usize, pub clip: Option<String>, pub frames: usize, pub heat_bone: Option<String>, pub wire: bool }
impl Default for RenderArgs {
    fn default() -> Self { RenderArgs { views: ["side", "front", "three_quarter", "top", "head"].map(String::from).to_vec(), width: 1200, height: 800, clip: None, frames: 8, heat_bone: None, wire: false } }
}

/// Fixed framing per view from the rest pose, so frames of a clip line up.
fn frame_for(src: &Source, view: &str, w: usize, h: usize) -> Result<gb_render::Camera> {
    let rest = src.scene(None, 0.0, None)?;
    let (lo, hi) = rest.bounds();
    // Pad for motion (legs swing, head dips).
    let pad = gb_core::scale(gb_core::sub(hi, lo), 0.06);
    // `part:UID`: a close-up of one part (its own bone; a library tip is UID_tip),
    // seen from outside the body, a quarter of the body size across.
    if let Some(uid) = view.strip_prefix("part:") {
        let limb_end = rest.joint_names().into_iter().filter(|n| n.starts_with(&format!("{uid}_")) && (n.ends_with("_L") || !n.ends_with("_R"))).last();
        let p = [uid.to_string(), format!("{uid}_L"), format!("{uid}_tip_L"), format!("{uid}_tip")].iter().cloned().chain(limb_end).find_map(|n| rest.joint(&n))
            .ok_or_else(|| anyhow!("no part {uid} to frame (use a part or limb uid)"))?;
        let center = gb_core::lerp3(lo, hi, 0.5);
        let mut out = gb_core::norm(gb_core::add(gb_core::norm(gb_core::sub(p, center)), [0.35, 0.3, 0.45]));
        out[1] = out[1].max(0.3); // never from below the ground
        let out = gb_core::norm(out);
        let d = gb_core::len(gb_core::sub(hi, lo)) * 0.42;
        let eye = gb_core::add(p, gb_core::scale(out, d));
        return Ok(gb_render::Camera { eye, target: p, fov_deg: 30.0, near: d / 100.0, far: d * 10.0 });
    }
    // `joint:BONE`: a close-up of one joint (a bone's head), from outside the body.
    if let Some(bone) = view.strip_prefix("joint:") {
        let p = rest.joint(bone).ok_or_else(|| anyhow!("no bone {bone} to frame"))?;
        let center = gb_core::lerp3(lo, hi, 0.5);
        let mut out = gb_core::norm(gb_core::add(gb_core::norm(gb_core::sub(p, center)), [0.5, 0.25, 0.3]));
        out[1] = out[1].max(0.2);
        let out = gb_core::norm(out);
        let d = gb_core::len(gb_core::sub(hi, lo)) * 0.55;
        let eye = gb_core::add(p, gb_core::scale(out, d));
        return Ok(gb_render::Camera { eye, target: p, fov_deg: 30.0, near: d / 100.0, far: d * 10.0 });
    }
    Ok(camera_for(view, gb_core::sub(lo, pad), gb_core::add(hi, pad), rest.joint("head"), rest.joint("fore_paw_L"), w as f64 / h as f64))
}

pub fn render_one(src: &Source, view: &str, clip: Option<&str>, t: f64, a: &RenderArgs) -> Result<Image> {
    let cam = frame_for(src, view, a.width, a.height)?;
    let mut scene = src.scene(clip, t, a.heat_bone.as_deref())?;
    if a.wire { for m in &mut scene.meshes { m.heat = None; } }
    Ok(render(&scene.meshes, &cam, &Options { width: a.width, height: a.height, wire: a.wire, ..Default::default() }))
}

/// Render views (rest, or `frames` evenly spaced frames of a clip) to `out`; also a contact sheet.
pub fn render_views(src: &Source, out: &Path, a: &RenderArgs, prefix: &str) -> Result<Value> {
    std::fs::create_dir_all(out)?;
    let mut files = vec![];
    let mut tiles = vec![];
    for view in &a.views {
        match &a.clip {
            None => {
                let img = render_one(src, view, None, 0.0, a)?;
                let f = out.join(format!("{prefix}{view}{}.png", a.heat_bone.as_ref().map(|b| format!("_{b}")).unwrap_or_default()));
                img.save(&f)?;
                files.push(f.display().to_string());
                tiles.push((view.clone(), img));
            }
            Some(c) => {
                let d = src.duration(c)?;
                let mut strip = vec![];
                for i in 0..a.frames {
                    let t = d * i as f64 / a.frames as f64;
                    let img = render_one(src, view, Some(c), t, a)?;
                    let f = out.join(format!("{prefix}{view}_{c}_{i:02}.png"));
                    img.save(&f)?;
                    files.push(f.display().to_string());
                    strip.push((format!("{c} {:.2}s", t), img));
                }
                let small: Vec<(String, Image)> = strip.into_iter().map(|(l, i)| (l, i.downsample(2))).collect();
                let sheet = contact_sheet(&small, small.len().min(4), Some(&format!("{view} / {c}")));
                let f = out.join(format!("{prefix}{view}_{c}_strip.png"));
                sheet.save(&f)?;
                files.push(f.display().to_string());
            }
        }
    }
    let mut sheet_file = Value::Null;
    if !tiles.is_empty() {
        let small: Vec<(String, Image)> = tiles.into_iter().map(|(l, i)| (l, i.downsample(2))).collect();
        let sheet = contact_sheet(&small, 3.min(small.len()), None);
        let f = out.join(format!("{prefix}contact_sheet.png"));
        sheet.save(&f)?;
        sheet_file = json!(f.display().to_string());
    }
    Ok(json!({"files": files, "contactSheet": sheet_file}))
}

/// MP4 of clips played back to back, each for at least `seconds` (whole loops), labelled.
pub fn render_video(src: &Source, out: &Path, clips: &[String], view: &str, seconds: f64, fps: f64, w: usize, h: usize, label: bool) -> Result<Value> {
    let a = RenderArgs { width: w, height: h, ..Default::default() };
    let cam = frame_for(src, view, w, h)?;
    let t0 = std::time::Instant::now();
    let mut jobs: Vec<(&str, f64)> = vec![];
    for c in clips {
        let d = src.duration(c)?;
        let loops = (seconds / d).ceil().max(1.0);
        let n = (loops * d * fps).round() as usize;
        for i in 0..n { jobs.push((c.as_str(), (i as f64 / fps) % d)); }
    }
    // Render frames in parallel chunks; stream them to ffmpeg in order.
    let mut enc = video::Mp4Writer::new(w, h, fps, out)?;
    for chunk in jobs.chunks(16) {
        let imgs: Vec<Result<Image>> = chunk.par_iter().map(|&(c, t)| {
            let scene = src.scene(Some(c), t, None)?;
            let mut img = render(&scene.meshes, &cam, &Options { width: a.width, height: a.height, ..Default::default() });
            if label { img.fill(0, 0, c.len() * 18 + 16, 34, [255, 255, 255]); img.text(8, 6, c, 3, [30, 30, 30]); }
            Ok(img)
        }).collect();
        for img in imgs { enc.push(&img?)?; }
    }
    let nframes = enc.finish()?;
    let secs = nframes as f64 / fps;
    Ok(json!({"video": out.display().to_string(), "frames": nframes, "seconds": secs, "clips": clips, "renderSeconds": t0.elapsed().as_secs_f64()}))
}
