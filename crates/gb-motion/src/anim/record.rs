//! Record animator clips into baked tracks (the Python baker's _record):
//! loops run three cycles to reach their steady state, then one cycle is
//! captured and closed; actions start from a settled idle.
use super::animator::*;
use super::bone_tracks::BoneTrack;
use super::m3::*;
use super::rig::AnimRig;
use anyhow::Context;
use gb_core::json as j;
use crate::clip::{Channel, Clip, Track};
use crate::dynamics::{simulate_frames, Chain};
use crate::pose::Poser;
use gb_core::math::*;
use serde_json::{json, Value};

/// Minimum keys per locomotion cycle, so linear playback between keys keeps planted feet still.
pub const MIN_CYCLE_KEYS: usize = 64;

pub struct Recorded { pub clip: Clip, pub travel: Vec<[f64; 4]> }

/// Bake one clip. `parents` is the asset hierarchy the tracks are written against.
/// A recipe-authored clip (motion.clips.NAME): either a loop on a base clip
/// with its own style and overlay tracks, or a new action from tracks.
fn parse_keys(v: &Value) -> Vec<(f64, f64)> { j::rows(v).iter().filter(|r| r.len() >= 2).map(|r| (r[0], r[1])).collect() }
fn parse_tracks(v: &Value) -> std::collections::HashMap<String, Vec<(f64, f64)>> {
    let mut out = std::collections::HashMap::new();
    for (k, x) in v.as_object().into_iter().flatten() {
        if k.starts_with("bone:") { continue; }
        // `LIMB.hand` keys are [t, x, y, z]: split into hand.x, hand.y, hand.z.
        if k.ends_with(".hand") {
            let rows: Vec<Vec<f64>> = j::rows(x).into_iter().filter(|r| r.len() >= 4).collect();
            for (c, i) in [("x", 1), ("y", 2), ("z", 3)] { out.insert(format!("{k}.{c}"), rows.iter().map(|r| (r[0], r[i])).collect()); }
        } else { out.insert(k.clone(), parse_keys(x)); }
    }
    out
}

/// Track names an authored clip may use.
pub const BODY_TRACKS: &[&str] = &["body_pitch", "body_roll", "body_lift", "spine_arch", "spine_bend", "spine_twist", "tail_lift",
    "crouch", "jump", "head_pitch", "head_yaw", "head_tilt", "mouth", "arms_up", "flap", "wave", "reach", "shake", "coil",
    "grasp", "finger_curl", "hand_to_mouth", "hold", "lift_hand", "release", "spread"];
/// Per-limb channels, written `KEY.channel` (one limb: arm_R) or `UID.channel` (both sides).
pub const LIMB_CHANNELS: &[&str] = &["hand", "weight", "swivel", "hand_pitch", "hand_yaw", "hand_roll"];

/// Reject a track name the animator would ignore, naming what is allowed.
fn check_tracks(rig: &AnimRig, parents: &[Option<usize>], clip: &str, spec: &Value) -> anyhow::Result<Vec<BoneTrack>> {
    let base = j::s(spec, "base");
    if base.is_some() && spec.get("tracks").is_some() {
        anyhow::bail!("motion.clips.{clip}: use overlay with base, or omit base to author tracks in seconds");
    }
    let procedural = base.unwrap_or(clip);
    let free_pose = (base.is_some() && is_free(procedural)) || procedural == "regrip";
    let mut bones = vec![];
    for field in ["tracks", "overlay"] {
        let Some(obj) = spec.get(field) else { continue };
        let tracks = obj.as_object().with_context(|| format!("motion.clips.{clip}.{field}: expected an object"))?;
        for (k, v) in tracks {
            if BODY_TRACKS.contains(&k.as_str()) { continue; }
            let path = format!("motion.clips.{clip}.{field}.{k}");
            if let Some(name) = k.strip_prefix("bone:") {
                bones.push(BoneTrack::parse(name, v, &rig.names, parents, field == "overlay").context(path)?);
                continue;
            }
            match k.rsplit_once('.') {
                Some((limb, ch)) if LIMB_CHANNELS.contains(&ch) => {
                    let mut matches = rig.limbs.iter().filter(|l| l.key == limb || l.uid == limb).peekable();
                    if matches.peek().is_none() {
                        let mut ks: Vec<&str> = rig.limbs.iter().map(|l| l.key.as_str()).collect(); ks.sort(); ks.dedup();
                        anyhow::bail!("{path}: no limb {limb:?}; limbs: {}", ks.join(", "));
                    }
                    for l in matches {
                        let unsupported = free_pose || matches!(l.role.as_str(), "tail" | "wing")
                            || (l.role == "leg" && ch != "swivel") || (ch == "swivel" && l.joints.len() < 3);
                        if unsupported {
                            anyhow::bail!("{path}: {} does not support {ch} in this pose; use bone:NAME.rotation or bone:NAME.translation", l.key);
                        }
                        if ch == "weight" && !["tracks", "overlay"].iter().any(|f| {
                            [&l.key, &l.uid].iter().any(|name| spec[*f].get(format!("{name}.hand")).is_some())
                        }) {
                            anyhow::bail!("{path}: weight requires a hand target for {}", l.key);
                        }
                    }
                    let width = if ch == "hand" { 4 } else { 2 };
                    let rows: Vec<Vec<f64>> = serde_json::from_value(v.clone()).with_context(|| format!("{path}: expected numeric keys"))?;
                    if rows.is_empty() || rows.iter().any(|r| r.len() != width) {
                        anyhow::bail!("{path}: expected nonempty keys of the form {}", if ch == "hand" { "[t, x, y, z]" } else { "[t, value]" });
                    }
                }
                Some((_, ch)) => anyhow::bail!("{path}: unknown limb channel {ch:?}; channels: {}", LIMB_CHANNELS.join(", ")),
                None => anyhow::bail!("{path}: unknown track; tracks: {}, LIMB.channel ({}), bone:NAME.rotation or bone:NAME.translation", BODY_TRACKS.join(", "), LIMB_CHANNELS.join(", ")),
            }
        }
    }
    Ok(bones)
}

/// Bake one clip. `parents` is the asset hierarchy the tracks are written against.
/// `custom` is the clip's recipe spec when it is authored (motion.clips.NAME).
pub fn record(rig: &AnimRig, name: &str, fps: f64, parents: &[Option<usize>], poser: &Poser, chains: &[Chain], custom: Option<&Value>) -> anyhow::Result<Recorded> {
    anyhow::ensure!(fps.is_finite() && fps > 0., "motion.fps: expected a positive sampling rate");
    let mut rig2 = rig.clone();
    let mut base = name.to_string();
    let mut authored: Option<(Action, bool, String)> = None;
    let mut bone_tracks = Vec::new();
    if let Some(spec) = custom {
        bone_tracks = check_tracks(rig, parents, name, spec)?;
        rig2.style = rig2.style.clone().with(spec.get("style").unwrap_or(&Value::Null));
        if let Some(b) = j::s(spec, "base") { base = b.to_string(); }
        else if spec.get("tracks").is_some() {
            let tracks = parse_tracks(&spec["tracks"]);
            let last = tracks.values().flat_map(|k| k.iter().map(|x| x.0)).fold(0.0, f64::max);
            let last = bone_tracks.iter().filter(|b| !b.phase).map(BoneTrack::end_time).fold(last, f64::max);
            let length = j::f(spec, "length", last.max(0.1));
            anyhow::ensure!(length.is_finite() && length > 0., "motion.clips.{name}.length: expected positive duration");
            // Each frame retains full local TRS for every bone until baking.
            // A mistyped time or chain delay must not request an unbounded recording.
            anyhow::ensure!(length * fps * rig.names.len() as f64 <= 8_000_000.,
                "motion.clips.{name}: more than 8 million bone samples; check key times, chain delay, length and fps");
            authored = Some((Action { length, tracks }, spec["loop"].as_bool() == Some(true), j::s(spec, "from").unwrap_or("idle").to_string()));
        } else { anyhow::bail!("motion.clips.{name}: give \"base\" (a clip to restyle) or \"tracks\" (a new action)"); }
    }
    let mut an = Animator::new(rig2);
    if let Some(wave) = custom.and_then(|v| v.get("finWave")) {
        let wave: super::fin_wave::FinWave = serde_json::from_value(wave.clone()).context("invalid finWave")?;
        wave.validate(rig, &base)?;
        anyhow::ensure!(authored.is_none() && an.rig.style.frequency > 0.0,
            "finWave needs a supported swim cycle and positive frequency");
        an.fin_wave = Some(wave);
    }
    if let Some(o) = custom.and_then(|c| c.get("overlay")) { an.overlay = Some(parse_tracks(o)); }
    let bname: &str = &base;
    let mut action_spec: Option<(bool, String)> = None;
    if let Some((act, lp, from)) = authored.take() {
        an.custom.insert(name.to_string(), act);
        an.clips.push(name.to_string());
        action_spec = Some((lp, from));
    }
    if action_spec.is_none() && !an.can_play(bname) { anyhow::bail!("clip {bname:?} is unavailable for this rig; available: {}", an.clips.join(", ")); }
    let variant = matches!(an.ground_variant(bname), Some(Variant::Direction(..) | Variant::Curve(..)));
    let mut looped = true;
    let mut frames = 0usize;
    let mut dt = 1.0 / fps;
    let length;
    let ty;
    if let Some((lp, from)) = &action_spec {
        // An authored action, from a settled idle or over a running gait.
        if matches!(from.as_str(), "walk" | "run" | "crawl") && an.can_play(from) {
            an.play(from);
            let c = an.cycle_length();
            an.advance_to(3.0 * c, 1.0 / fps);
        } else {
            an.play("idle");
            an.advance_to(IDLE_LOOP, 1.0 / fps);
        }
        an.play(name);
        length = an.action_def(name).length;
        looped = *lp;
        ty = if *lp { "locomotion" } else { "action" };
    } else if bname == "idle" {
        an.play("idle");
        an.advance_to(IDLE_LOOP, 1.0 / fps);
        length = IDLE_LOOP;
        ty = "idle";
    } else if GROUND_CLIPS.contains(&bname) || variant {
        an.play(bname);
        // One whole stride at the rate the legs actually step: directional and
        // turning variants step faster or slower than the natural cycle (the
        // Python baker used the natural cycle, so those loops popped at the seam).
        let cyc = if !an.legs.is_empty() { 1.0 / an.gait_freq.max(1e-6) }
            else if bname == "crawl" { an.cycle_length() } else { 1.0 / an.slither_rate().max(0.05) };
        frames = MIN_CYCLE_KEYS.max((cyc * fps).round() as usize);
        dt = cyc / frames as f64;
        for _ in 0..frames * 3 { an.step(dt); }
        // A turn or sidestep eases the step rate in during warm-up: measure the
        // stride once it is steady and settle one more cycle at that length.
        let cyc = if !an.legs.is_empty() { 1.0 / an.gait_freq.max(1e-6) } else { cyc };
        frames = MIN_CYCLE_KEYS.max((cyc * fps).round() as usize);
        dt = cyc / frames as f64;
        for _ in 0..frames { an.step(dt); }
        length = cyc;
        ty = "locomotion";
    } else if is_free(bname) {
        an.play(bname);
        length = an.cycle_length();
        if an.fin_wave.is_some() {
            anyhow::ensure!(length * fps >= MIN_CYCLE_KEYS as f64 &&
                length * fps * rig.names.len() as f64 <= 8_000_000.,
                "finWave needs at least {MIN_CYCLE_KEYS} samples within the recording budget");
        }
        looped = FREE_LOOPS.contains(&bname);
        ty = if looped { "locomotion" } else { "action" };
    } else if bname == "walk_halt" {
        an.play("walk");
        let c = an.cycle_length();
        an.advance_to(2.0 * c, 1.0 / fps);
        an.play(bname);
        length = an.action_def(bname).length;
        looped = false;
        ty = "action";
    } else if let Some(Variant::Turn(_)) = an.ground_variant(bname) {
        an.play(bname);
        length = 0.0;
        looped = false;
        ty = "action";
    } else {
        an.play("idle");
        an.advance_to(IDLE_LOOP, 1.0 / fps);
        an.play(bname);
        length = an.action_def(bname).length;
        looped = false;
        ty = "action";
    }
    // A turn in place runs until it settles (capped), like the Python bake_turn.
    let turning = action_spec.is_none() && matches!(an.ground_variant(bname), Some(Variant::Turn(_)));
    if frames == 0 && !turning {
        frames = ((length * fps).round() as usize).max(2);
        dt = length / frames as f64;
    }
    let initial = an.world.inv();
    let n = an.rest.len();
    let mut quats: Vec<Vec<Quat>> = vec![];
    let mut trans: Vec<Vec<V3>> = vec![];
    let mut scales: Vec<Vec<V3>> = vec![];
    let mut travel: Vec<[f64; 4]> = vec![];
    let mut stance: Vec<Vec<bool>> = vec![];
    let leg_keys: Vec<String> = an.legs.iter().map(|&si| an.limb(si).key.clone()).collect();
    let mut f = 0usize;
    let mut done_at: Option<usize> = None;
    loop {
        let (q, t, sc) = local_pose(&an.g, parents, n);
        quats.push(q);
        trans.push(t);
        scales.push(sc);
        let tr = initial.then(&an.world);
        let fwd = tr.b.mv(BACKV);
        travel.push([tr.o[0], tr.o[1], tr.o[2], fwd[0].atan2(fwd[2]).to_degrees()]);
        stance.push(an.legs.iter().map(|&si| {
            let sole = an.world.apply(an.contact(si));
            !an.st[si].swinging && sole[1] < 0.01 * an.st[si].length
        }).collect());
        if turning {
            if done_at.is_none() && an.motion_done() { done_at = Some(f); }
            if f >= (12.0 * fps) as usize || done_at.map_or(false, |d| f - d >= (0.25 * fps).round() as usize) { break; }
        } else if f >= frames { break; }
        an.step(dt);
        f += 1;
    }
    let frames = quats.len() - 1;
    let duration = if turning { frames as f64 / fps } else { length };
    for track in &bone_tracks { track.apply(duration, looped, &mut quats, &mut trans); }
    if looped {
        quats[frames] = quats[0].clone();
        trans[frames] = trans[0].clone();
        scales[frames] = scales[0].clone();
        stance[frames] = stance[0].clone();
    }
    let speed = if ty == "locomotion" || is_free(bname) { an.speed } else { 0.0 };
    // Secondary follow-through on looping clips (frames wrap).
    let mut secondary = vec![];
    if looped && !chains.is_empty() {
        let mut lq: Vec<Vec<Quat>> = quats.clone();
        secondary = simulate_frames(poser, &mut lq, &trans, chains, frames as f64 / duration, speed);
        quats = lq;
    }
    let times: Vec<f32> = (0..=frames).map(|i| (i as f64 * duration / frames as f64) as f32).collect();
    let mut tracks = vec![];
    for b in 1..n {
        let mut vals: Vec<[f32; 4]> = Vec::with_capacity(frames + 1);
        let mut moving = bone_tracks.iter().any(|track| track.rotates(b));
        for fq in &quats {
            let mut q = fq[b];
            if let Some(pv) = vals.last() {
                let d = pv[0] as f64 * q[0] + pv[1] as f64 * q[1] + pv[2] as f64 * q[2] + pv[3] as f64 * q[3];
                if d < 0.0 { q = [-q[0], -q[1], -q[2], -q[3]]; }
            }
            vals.push(q.map(|x| x as f32));
            if q[3].abs() < 0.999999 { moving = true; }
        }
        if moving { tracks.push(Track { bone: b, channel: Channel::Rotation(vals) }); }
    }
    for b in 1..n {
        let rest_local = poser.rest_local[b];
        if bone_tracks.iter().any(|track| track.translates(b)) || trans.iter().any(|t| len(sub(t[b], rest_local)) > 1e-6) {
            tracks.push(Track { bone: b, channel: Channel::Translation(trans.iter().map(|t| t[b].map(|x| x as f32)).collect()) });
        }
    }
    for b in 0..n {
        if scales.iter().any(|s| len(sub(s[b], [1.0; 3])) > 1e-6) {
            tracks.push(Track { bone: b, channel: Channel::Scale(scales.iter().map(|s| s[b].map(|x| x as f32)).collect()) });
        }
    }
    // Footfall events from the recorded stance.
    let mut events = vec![];
    for (k, key) in leg_keys.iter().enumerate() {
        for i in 0..frames {
            let (a, b) = (stance[i][k], stance[(i + 1).min(frames)][k]);
            if a != b {
                let ph = (i + 1) as f64 / frames as f64;
                events.push(json!({"time": round_dp(ph * duration, 6), "phase": round_dp(ph % 1.0, 6), "type": if b { "footdown" } else { "footup" }, "foot": key}));
            }
        }
    }
    // A foot in the air throughout (flight, a tucked leg) gets a footup at the start.
    for (k, key) in leg_keys.iter().enumerate() {
        if stance.iter().all(|s| !s[k]) && !events.iter().any(|e| e["foot"] == json!(key)) {
            events.push(json!({"time": 0.0, "phase": 0.0, "type": "footup", "foot": key}));
        }
    }
    events.sort_by(|a, b| a["time"].as_f64().partial_cmp(&b["time"].as_f64()).unwrap().then_with(|| a["foot"].as_str().cmp(&b["foot"].as_str())));
    let report = json!({
        "name": name, "duration": duration, "frames": frames + 1, "loop": looped, "speed": speed, "type": ty,
        "engine": "animator", "events": events, "grounded": !is_free(bname), "base": bname, "authored": custom.is_some(), "drop": match bname { "idle" => an.stand_settle, "run" => an.run_settle, _ => an.walk_settle }, "clamped": 0, "maxReach": Value::Null,
        "travel": if looped && ty == "locomotion" && !variant { Value::Null } else { json!(travel.iter().map(|t| t.map(|x| round_dp(x, 6))).collect::<Vec<_>>()) },
        "gait": {"walkSpeed": an.walk_speed, "runSpeed": an.run_speed, "duty": an.duty, "legs": an.legs.len(), "humanoid": an.humanoid},
        "secondary": secondary.iter().map(|(c, d)| json!({"chain": c, "peakDeg": (d * 100.0).round() / 100.0})).collect::<Vec<_>>(),
    });
    Ok(Recorded { clip: Clip { name: name.into(), duration, times, tracks, report }, travel })
}

/// Local rotations, translations and scales against the asset hierarchy
/// (glTF TRS: a local basis decomposes as rotation times axis scale).
fn local_pose(g: &[X], parents: &[Option<usize>], n: usize) -> (Vec<Quat>, Vec<V3>, Vec<V3>) {
    let mut q = vec![QID; n];
    let mut t = vec![[0.0; 3]; n];
    let mut sc = vec![[1.0; 3]; n];
    for i in 0..n {
        let local = match parents[i] { None => g[i], Some(p) => g[p].inv().then(&g[i]) };
        let s = [len(local.b.col(0)), len(local.b.col(1)), len(local.b.col(2))];
        q[i] = local.b.normalized().to_quat();
        t[i] = local.o;
        sc[i] = s;
    }
    (q, t, sc)
}

/// Posed world transforms per frame, stepped exactly as `record` steps
/// (no dynamics, no export): for parity checks against the Python animator.
pub fn debug_frames(rig: &AnimRig, name: &str, fps: f64) -> Vec<Vec<[f64; 12]>> {
    let mut an = Animator::new(rig.clone());
    let mut frames;
    let dt;
    if GROUND_CLIPS.contains(&name) {
        an.play(name);
        // One whole stride at the rate the legs actually step: directional and
        // turning variants step faster or slower than the natural cycle (the
        // Python baker used the natural cycle, so those loops popped at the seam).
        let cyc = if !an.legs.is_empty() { 1.0 / an.gait_freq.max(1e-6) }
            else if name == "crawl" { an.cycle_length() } else { 1.0 / an.slither_rate().max(0.05) };
        frames = MIN_CYCLE_KEYS.max((cyc * fps).round() as usize);
        dt = cyc / frames as f64;
        for _ in 0..frames * 3 { an.step(dt); }
    } else if name == "idle" {
        an.play("idle");
        an.advance_to(IDLE_LOOP, 1.0 / fps);
        frames = (IDLE_LOOP * fps).round() as usize;
        dt = IDLE_LOOP / frames as f64;
    } else if is_free(name) {
        an.play(name);
        let l = an.cycle_length();
        frames = (l * fps).round() as usize;
        dt = l / frames as f64;
    } else {
        an.play("idle");
        an.advance_to(IDLE_LOOP, 1.0 / fps);
        an.play(name);
        let l = actions()[name].length;
        frames = (l * fps).round() as usize;
        dt = l / frames as f64;
    }
    frames = frames.max(2);
    let mut out = vec![];
    for f in 0..=frames {
        out.push(an.g.iter().map(|x| { let b = &x.b.0; [b[0][0], b[0][1], b[0][2], b[1][0], b[1][1], b[1][2], b[2][0], b[2][1], b[2][2], x.o[0], x.o[1], x.o[2]] }).collect());
        if f < frames { an.step(dt); }
    }
    out
}
