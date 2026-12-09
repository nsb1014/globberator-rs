//! Keyframe parity against the JS reference clips.
use gb_core::Recipe;
use gb_motion::{build_clips, Channel};
use serde_json::Value;
use std::path::PathBuf;

fn check(name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
    let mut recipe = Recipe::load(&dir.join("recipe.json")).unwrap();
    // Parity is against the JS engine: disable features it never had.
    recipe.0["compat"] = "globberator-3js".into();
    let theirs: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("clips.json")).unwrap()).unwrap();
    let asset = gb_rig::assemble(&recipe, &Default::default()).unwrap();
    let clips = build_clips(&asset, &recipe, None).unwrap();
    let theirs = theirs.as_array().unwrap();
    assert_eq!(clips.len(), theirs.len());
    for (c, t) in clips.iter().zip(theirs) {
        assert_eq!(c.name, t["name"].as_str().unwrap());
        assert!((c.duration - t["duration"].as_f64().unwrap()).abs() < 1e-9);
        let tr = t["tracks"].as_array().unwrap();
        let names: Vec<String> = c.tracks.iter().map(|k| format!("{}.{}", asset.bones[k.bone].name, match k.channel { Channel::Rotation(_) => "quaternion", _ => "position" })).collect();
        let theirs_names: Vec<&str> = tr.iter().map(|k| k["name"].as_str().unwrap()).collect();
        assert_eq!(names, theirs_names, "{} track list", c.name);
        // Short cycles are baked at an integer multiple of the JS rate: compare
        // the shared keys. Ear springs integrate at the finer step, so skip them there.
        let theirs_keys = t["report"]["frames"].as_u64().map(|n| n as usize).unwrap_or(c.times.len());
        let mult = (c.times.len() - 1) / (theirs_keys - 1);
        assert_eq!((theirs_keys - 1) * mult, c.times.len() - 1, "{} key multiple", c.name);
        let (mut worst_q, mut worst_p) = (0f64, 0f64);
        for (k, tk) in c.tracks.iter().zip(tr) {
            let v: Vec<f64> = tk["values"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
            if mult > 1 && asset.bones[k.bone].name.contains("ear") { continue; }
            match &k.channel {
                Channel::Rotation(q) => for (i, qq) in q.iter().step_by(mult).enumerate() {
                    let sgn = if (0..4).map(|j| qq[j] as f64 * v[4 * i + j]).sum::<f64>() < 0.0 { -1.0 } else { 1.0 };
                    // Component difference ~ half the rotation angle for small errors.
                    let d = (0..4).map(|j| (qq[j] as f64 - sgn * v[4 * i + j]).abs()).fold(0.0, f64::max);
                    worst_q = worst_q.max(2.0 * d);
                },
                Channel::Translation(p) => for (i, pp) in p.iter().step_by(mult).enumerate() {
                    for j in 0..3 { worst_p = worst_p.max((pp[j] as f64 - v[3 * i + j]).abs()); }
                },
                Channel::Scale(_) => panic!("JS clips have no scale tracks"),
            }
        }
        let rr = &c.report;
        let tt = &t["report"];
        eprintln!("{name}/{}: worst rot {worst_q:.2e} rad, pelvis {worst_p:.2e}, speed {} vs {}, drop {} vs {}", c.name, rr["speed"], tt["speed"], rr["drop"], tt["drop"]);
        assert!(worst_q < 1e-3, "{} rotation differs by {worst_q} rad", c.name);
        assert!(worst_p < 1e-4, "{} pelvis differs by {worst_p}", c.name);
        let (ea, eb) = (rr["events"].as_array().unwrap(), tt["events"].as_array().unwrap());
        assert_eq!(ea.len(), eb.len(), "{} events", c.name);
        for (a, b) in ea.iter().zip(eb) {
            assert_eq!(a["type"], b["type"]);
            assert_eq!(a["foot"], b["foot"]);
            assert!((a["time"].as_f64().unwrap() - b["time"].as_f64().unwrap()).abs() < 1e-9);
        }
    }
}

#[test] fn beagle_clip_parity() { check("beagle"); }
#[test] fn template_clip_parity() { check("template"); }
