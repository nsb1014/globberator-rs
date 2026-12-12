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
    // `joint:BONE`: a close-up of one joint, from the side that sees the most
    // of what it moves (see `joint_camera`); a GLB has no weights to say what
    // that is, so it is seen from outside the body.
    if let Some(bone) = view.strip_prefix("joint:") {
        if let Source::Asset { asset, .. } = src { return joint_camera(asset, bone); }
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

/// A close-up of one joint. The focus is the skin the joint moves or blends
/// within a reach of the joint (twice the bone it turns, at least its blend
/// zone). Of 26 directions around it, none from below the ground, the camera
/// takes the one that sees the most focus vertices unblocked on the rest
/// mesh (horns, armour or a neighbour in front count against a direction),
/// preferring a view along the bend axis, where the bend reads in the
/// picture plane. It frames the focus, not the body.
pub fn joint_camera(asset: &Asset, bone: &str) -> Result<gb_render::Camera> {
    use gb_core::math::*;
    let b = *asset.bone_index.get(bone).ok_or_else(|| anyhow!("no bone {bone} to frame"))?;
    let (heads, tails, _) = crate::diag::bone_frames(asset);
    let joint = heads[b];
    let mut moved = vec![false; asset.bones.len()];
    for i in 0..asset.bones.len() {
        let mut c = Some(i);
        while let Some(k) = c { if k == b { moved[i] = true; break; } c = asset.bones[k].parent; }
    }
    let n = asset.vertex_count();
    let at = |v: usize| [asset.positions[3 * v] as f64, asset.positions[3 * v + 1] as f64, asset.positions[3 * v + 2] as f64];
    let w: Vec<f64> = (0..n).map(|v| (0..4).filter(|&k| moved[asset.skin_index[4 * v + k] as usize]).map(|k| asset.skin_weight[4 * v + k] as f64).sum()).collect();
    let blended = (0..n).filter(|&v| w[v] > 0.05 && w[v] < 0.95).map(|v| len(sub(at(v), joint))).fold(0.0, f64::max);
    let reach = (2.0 * len(sub(tails[b], heads[b]))).max(blended).max(1e-4);
    let focus: Vec<usize> = (0..n).filter(|&v| w[v] > 0.05 && len(sub(at(v), joint)) <= reach).collect();
    if focus.is_empty() { anyhow::bail!("bone {bone} moves no skin to frame"); }
    // Frame the focus: its centre and the sphere around it.
    let mut target = [0.0; 3];
    for &v in &focus { target = add(target, at(v)); }
    let target = scale(target, 1.0 / focus.len() as f64);
    let radius = focus.iter().map(|&v| len(sub(at(v), target))).fold(0.0, f64::max).max(1e-4);
    let dist = radius / (15f64.to_radians().sin()) * 1.05;
    // The bend axis, as the range-of-motion sweep defines it.
    let mut a = sub(tails[b], heads[b]);
    if dot(a, a) < 1e-12 { if let Some(p) = asset.bones[b].parent { a = sub(heads[b], heads[p]); } }
    let a = if dot(a, a) > 1e-12 { norm(a) } else { [0.0, 1.0, 0.0] };
    let reference = if dot(a, [0.0, 1.0, 0.0]).abs() < 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let bend = norm(cross(a, reference));
    let bvh = gb_game::bvh::Bvh::new(&asset.positions, &asset.indices);
    let step = (focus.len() / 600).max(1);
    let sample: Vec<usize> = focus.iter().step_by(step).copied().collect();
    let mut dirs = vec![];
    for x in -1i32..=1 { for y in -1i32..=1 { for z in -1i32..=1 {
        if (x, y, z) == (0, 0, 0) { continue; }
        let d = norm([x as f64, y as f64, z as f64]);
        if d[1] < -0.2 { continue; } // never from below the ground
        dirs.push(d);
    } } }
    let eps = radius * 1e-3;
    let best = dirs.par_iter().map(|&d| {
        let eye = add(target, scale(d, dist));
        let seen = sample.iter().filter(|&&v| {
            let p = at(v);
            let to = sub(eye, p);
            let l = len(to);
            let dir = scale(to, 1.0 / l);
            // The vertex faces the camera and nothing lies between them.
            let nrm = [asset.normals[3 * v] as f64, asset.normals[3 * v + 1] as f64, asset.normals[3 * v + 2] as f64];
            dot(nrm, dir) > 0.0 && bvh.raycast(add(p, scale(dir, eps)), dir, 0.0, l).is_none()
        }).count() as f64 / sample.len() as f64;
        (seen * (0.4 + 0.6 * dot(d, bend).abs()), d)
    }).collect::<Vec<_>>().into_iter().fold((f64::NEG_INFINITY, [0.0, 0.0, 1.0]), |a, b| if b.0 > a.0 + 1e-9 { b } else { a });
    let eye = add(target, scale(best.1, dist));
    Ok(gb_render::Camera { eye, target, fov_deg: 30.0, near: dist / 100.0, far: dist * 10.0 })
}

/// Render with a given camera (for strips that hold one camera across frames).
pub fn render_at(src: &Source, cam: &gb_render::Camera, clip: Option<&str>, t: f64, a: &RenderArgs) -> Result<Image> {
    let mut scene = src.scene(clip, t, a.heat_bone.as_deref())?;
    if a.wire { for m in &mut scene.meshes { m.heat = None; } }
    Ok(render(&scene.meshes, cam, &Options { width: a.width, height: a.height, wire: a.wire, ..Default::default() }))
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
