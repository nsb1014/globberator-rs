use gb_core::{math::*, Recipe};
use gb_motion::{anim::AnimRig, build_clips, Channel, Clip};
use gb_rig::{assemble, AssembleOptions, Asset};
use serde_json::json;
use std::path::Path;

fn showcase(name: &str) -> (Recipe, Asset) {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/{name}/recipe.json"));
    let recipe = Recipe::load(&path).unwrap();
    let asset = assemble(
        &recipe,
        &AssembleOptions {
            voxel: Some(0.02),
            ..Default::default()
        },
    )
    .unwrap();
    (recipe, asset)
}

fn translation(c: &Clip, b: usize) -> &[[f32; 3]] {
    c.tracks
        .iter()
        .find_map(|t| match &t.channel {
            Channel::Translation(v) if t.bone == b => Some(v.as_slice()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn bone_overlays_follow_the_exported_hierarchy_in_all_modes() {
    for (name, base, uid) in [
        ("beagle", "walk", "fore"),
        ("moth", "fly", "forewing"),
        ("ray", "swim", "pectoral"),
    ] {
        let (mut recipe, asset) = showcase(name);
        let rig = AnimRig::from_asset(&asset, &recipe).unwrap();
        let limb = rig.limbs.iter().find(|l| l.uid == uid).unwrap();
        let (parent, child) = (limb.bones[0], limb.bones[1]);
        let channel = format!("bone:{}.translation", rig.names[parent]);
        recipe.0["motion"]["clips"]["edited"] = json!({
            "base": base, "overlay": {
                (channel): {
                    "keys": [[0,0,0,0],[0.5,0.1,0,0],[1,0,0,0]],
                    "chain": [rig.names[child]], "delay": 0.5
                }
            }
        });
        let clips = build_clips(&asset, &recipe, Some(&["edited".into()])).unwrap();
        let t = translation(&clips[0], child);
        let x = (rig.rest[child][0] - rig.rest[parent][0]) as f32;
        assert!((t[0][0] - x - 0.1).abs() < 1e-5, "{name}");
        assert!((t[t.len() / 2][0] - x).abs() < 0.005, "{name}");
        assert_eq!(t.first(), t.last());

        recipe.0["motion"]["clips"]["edited"]["overlay"] =
            json!({(format!("{uid}.hand")):[[0,0,0,1]]});
        let err = build_clips(&asset, &recipe, Some(&["edited".into()])).unwrap_err();
        assert!(err.to_string().contains("does not support hand"), "{err:#}");
    }
}

#[test]
fn actions_infer_duration_with_chain_delay_and_rotate_locally() {
    let (mut recipe, asset) = showcase("beagle");
    recipe.0["motion"]["clips"] = json!({
        "edited": {"tracks":{
            "bone:spine1.rotation": {"keys":[[0,0,0,0],[0.75,0,0,60]],"chain":["spine2"],"delay":0.25}
        }},
        "original":{"length":1.0, "tracks":{}}
    });
    let clips = build_clips(&asset, &recipe, Some(&["edited".into(), "original".into()])).unwrap();
    assert_eq!(clips[0].duration, 1.);
    let end_rotation = |clip: &Clip| {
        let mut q = vec![QID; asset.bones.len()];
        clip.sample(
            clip.duration,
            &mut q,
            &mut vec![[0.; 3]; asset.bones.len()],
            &mut vec![[1.; 3]; asset.bones.len()],
        );
        q[asset.bone_index["spine2"]]
    };
    let added = quat_mul(quat_conj(end_rotation(&clips[1])), end_rotation(&clips[0]));
    let p = quat_rotate(added, [1., 0., 0.]);
    assert!(len(sub(p, [0.5, 3f64.sqrt() / 2., 0.])) < 1e-5, "{p:?}");

    for (k, v) in [
        ("bone:missing.rotation", json!([[0, 0, 0, 1]])),
        ("bone:head.translation", json!([[0, 0, 0]])),
        (
            "bone:head.rotation",
            json!({"keys":[[0,0,0,1]], "chain":["spine1"]}),
        ),
        ("bone:head.rotation", json!([[1, 0, 0, 1], [0, 1, 1, 1]])),
        ("bone:head.swing", json!([[0, 0, 0, 1]])),
    ] {
        recipe.0["motion"]["clips"]["edited"]["tracks"] = json!({(k):v});
        let err = build_clips(&asset, &recipe, Some(&["edited".into()])).unwrap_err();
        assert!(err.to_string().contains(k), "{err:#}");
    }
}

#[test]
fn cruise_mirrors_fin_lift_and_delays_the_tips_without_paddling() {
    let (mut recipe, asset) = showcase("ray");
    let rig = AnimRig::from_asset(&asset, &recipe).unwrap();
    let fins: Vec<_> = rig.limbs.iter().filter(|l| l.uid == "pectoral").collect();
    let clips = build_clips(&asset, &recipe, None).unwrap();
    let c = &clips[0];
    assert_eq!(c.name, "pelagic_cruise");
    assert_eq!(c.times.len(), 125);
    let mut peaks = Vec::new();
    for joint in 0..5 {
        let rotations = |bone| {
            c.tracks
                .iter()
                .find_map(|t| match &t.channel {
                    Channel::Rotation(v) if t.bone == bone => Some(v),
                    _ => None,
                })
                .unwrap()
        };
        let left = rotations(fins[0].bones[joint]);
        let right = rotations(fins[1].bones[joint]);
        assert_eq!(left.first(), left.last());
        for (a, b) in left.iter().zip(right) {
            assert!((a[2] + b[2]).abs() < 1e-5);
            assert!((a[0] - b[0]).abs() < 1e-5);
            assert!(a[1].abs() < 0.01 && b[1].abs() < 0.01);
        }
        // Compare the upstroke only. A delayed tip can still be finishing
        // the previous downstroke at frame zero.
        let sign = left[31][2].signum();
        let (frame, q) = left
            .iter()
            .take(62)
            .enumerate()
            .max_by(|a, b| (sign * a.1[2]).total_cmp(&(sign * b.1[2])))
            .unwrap();
        assert!(q[2].abs() > 0.04);
        peaks.push(frame);
    }
    assert!(peaks.windows(2).all(|f| f[0] < f[1]), "{peaks:?}");
    recipe.0["motion"]["clips"]["pelagic_cruise"]["finWave"]["bend"] = json!([20]);
    let err = build_clips(&asset, &recipe, None).unwrap_err();
    assert!(err.to_string().contains("paired fin"));
}

#[test]
fn named_gallop_gathers_and_extends_independently_of_run() {
    let (mut recipe, asset) = showcase("beagle");
    let clips = build_clips(&asset, &recipe, None).unwrap();
    assert!(clips.iter().any(|c| c.name == "run"));
    let c = clips.iter().find(|c| c.name == "gallop").unwrap();
    assert_eq!(c.report["engine"], "quadruped");
    assert_eq!(c.times.len(), 25);
    let rig = AnimRig::from_asset(&asset, &recipe).unwrap();
    let paw = |uid| {
        rig.limbs
            .iter()
            .find(|l| l.uid == uid)
            .unwrap()
            .bones
            .last()
            .copied()
            .unwrap()
    };
    let (fore, hind) = (paw("fore"), paw("hind"));
    let mut spans = vec![];
    for &t in &c.times {
        let (_, pos) = gb_motion::pose_at(&asset, Some(c), t.into());
        spans.push(pos[fore][2] - pos[hind][2]);
    }
    assert!(spans.iter().any(|&s| s > 1.65), "{spans:?}");
    assert!(spans.iter().any(|&s| s.abs() < 0.25), "{spans:?}");
    let specs = &mut recipe.0["motion"]["clips"];
    specs["run"] = json!({"period": 0.6});
    let named = gb_motion::quadruped::clip_specs(&recipe);
    assert_eq!(named["gallop"]["period"], json!(0.4));
    recipe.0["motion"]["clips"]
        .as_object_mut()
        .unwrap()
        .remove("gallop");
    let legacy = gb_motion::quadruped::clip_specs(&recipe);
    assert_eq!(legacy["gallop"]["period"], json!(0.6));
}

#[test]
fn gait_bakes_moving_carriers_before_ik_and_respects_authored_flexion() {
    let (mut recipe, asset) = showcase("beagle");
    let gallop = ["gallop".into()];
    let clip = build_clips(&asset, &recipe, Some(&gallop))
        .unwrap()
        .remove(0);
    let params = &recipe.0["motion"]["clips"]["gallop"]["legs"]["foreleg"];
    let limits = &params["bendLimits"];
    for side in ["L", "R"] {
        let bone = |name| asset.bone_index[&format!("fore_{name}_{side}")];
        assert_eq!(asset.bones[bone("paw")].parent, Some(bone("lower")));
        assert!(asset
            .bone_index
            .contains_key(&format!("hind_pastern_{side}")));
        let shift = translation(&clip, bone("girdle"));
        assert_eq!(shift.first(), shift.last());
        assert!(shift.iter().any(|t| t != &shift[0]));
        for &time in &clip.times {
            let (_, p) = gb_motion::pose_at(&asset, Some(&clip), time.into());
            let (a, b, c) = (p[bone("upper")], p[bone("lower")], p[bone("paw")]);
            let flex = dot(norm(sub(b, a)), norm(sub(c, b)))
                .clamp(-1., 1.)
                .acos()
                .to_degrees();
            assert!(
                flex >= limits[0].as_f64().unwrap() - 0.001
                    && flex <= limits[1].as_f64().unwrap() + 0.001,
                "{side} at {time}: {flex}"
            );
        }
        assert!(
            clip.report["legs"][format!("fore_{side}")]["stanceError"]
                .as_f64()
                .unwrap()
                < 1e-5
        );
    }
    // The first sample applies even during stance. The paw stays planted.
    let (_, p) = gb_motion::pose_at(&asset, Some(&clip), 0.);
    let leg = sub(
        p[asset.bone_index["hind_paw_L"]],
        p[asset.bone_index["hind_pastern_L"]],
    );
    let angle = (-leg[2]).atan2(-leg[1]).to_degrees();
    let first = recipe.0["motion"]["clips"]["gallop"]["legs"]["hindleg"]["pasternCycle"][0]
        .as_f64()
        .unwrap();
    assert!((angle - first).abs() < 0.01, "{angle} vs {first}");
    assert!(
        clip.report["legs"]["hind_L"]["stanceError"]
            .as_f64()
            .unwrap()
            < 1e-5
    );

    recipe.0["motion"]["clips"]["gallop"]["legs"]["foreleg"]["girdleCycle"] = json!([[0, 0, 0]]);
    let err = build_clips(&asset, &recipe, Some(&gallop)).unwrap_err();
    assert!(err.to_string().contains("girdleCycle"));
}

#[test]
fn default_trot_keeps_the_hock_behind_the_shank_on_shortened_legs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../gb-tools/templates/quadruped.json");
    let mut recipe = Recipe::load(&path).unwrap();
    for fitted in [false, true] {
        if fitted {
            // Rounded side-view fit from the landmark transfer demo.
            recipe.0["limbs"][0]["rootOffset"] = json!([0., 0.003, -0.123]);
            recipe.0["limbs"][0]["segments"] = json!([
                [0.009, -0.194, -0.018],
                [0., -0.320, 0.075],
                [0.003, -0.048, 0.015]
            ]);
            recipe.0["limbs"][1]["segments"] = json!([
                [0.032, -0.228, -0.016],
                [-0.004, -0.182, -0.257],
                [-0.006, -0.203, 0.006]
            ]);
        }
        let asset = assemble(
            &recipe,
            &AssembleOptions {
                voxel: Some(0.02),
                ..Default::default()
            },
        )
        .unwrap();
        let clip = build_clips(&asset, &recipe, Some(&["trot".into()]))
            .unwrap()
            .remove(0);
        for side in ["L", "R"] {
            assert!(
                clip.report["legs"][format!("hind_{side}")]["stanceError"]
                    .as_f64()
                    .unwrap()
                    < 1e-5
            );
            for i in 0..96 {
                let time = clip.duration * i as f64 / 96.;
                let (_, p) = gb_motion::pose_at(&asset, Some(&clip), time);
                let joint = |name| p[asset.bone_index[&format!("hind_{name}_{side}")]];
                let thigh = sub(joint("lower"), joint("upper"));
                let shank = sub(joint("pastern"), joint("lower"));
                let foot = sub(joint("paw"), joint("pastern"));
                assert!(
                    thigh[1] < 0. && cross(shank, foot)[0] < 0.,
                    "hind_{side} at {time}, fitted={fitted}"
                );
            }
        }
    }
}

#[test]
fn trot_head_carriage_does_not_change_the_foot_solve() {
    let (mut recipe, asset) = showcase("beagle");
    let trot = ["trot".into()];
    let bake = |r: &Recipe| build_clips(&asset, r, Some(&trot)).unwrap().remove(0);
    let relaxed = bake(&recipe);
    recipe.0["motion"]["clips"]["trot"]["headNod"]
        .as_object_mut()
        .unwrap()
        .remove("bias");
    let neutral = bake(&recipe);
    let head = asset.bone_index["head"];
    for &time in &relaxed.times {
        let (_, a) = gb_motion::pose_at(&asset, Some(&relaxed), time.into());
        let (_, b) = gb_motion::pose_at(&asset, Some(&neutral), time.into());
        assert!(a[head][1] < b[head][1]);
        for name in ["fore_paw_L", "fore_paw_R", "hind_paw_L", "hind_paw_R"] {
            let i = asset.bone_index[name];
            assert_eq!(a[i], b[i]);
        }
    }
}

#[test]
fn recipes_can_hold_gaze_and_turn_off_procedural_tail_motion() {
    let (mut recipe, asset) = showcase("beagle");
    // Isolate procedural motion from the separate spring follow-through.
    for limb in recipe.0["limbs"].as_array_mut().unwrap() {
        if limb["role"] == "tail" {
            limb["dynamics"] = json!(false);
        }
    }
    recipe.0["motion"]["clips"]["quiet"] =
        json!({"base":"idle","style":{"headSweep":0,"tailWag":0}});
    recipe.0["motion"]["clips"]["hold"] = json!({"base":"idle","overlay":{"head_yaw":[[0,0],[1,0]]}});
    recipe.0["motion"]["clips"]["quiet_walk"] = json!({"base":"walk","style":{"tailWag":0}});
    recipe.0["motion"]["clips"]["raised"] =
        json!({"base":"idle","style":{"tailWag":0},"overlay":{"tail_lift":[[0,20],[1,20]]}});
    let names = ["idle","quiet","hold","walk","quiet_walk","raised"].map(String::from);
    let clips = build_clips(&asset, &recipe, Some(&names)).unwrap();
    let head = asset.bone_index["head"];
    let tail = asset.bone_index["tail_0"];
    let rotates = |c: &Clip, b| c.tracks.iter().any(|t| t.bone == b && matches!(t.channel, Channel::Rotation(_)));
    assert!(rotates(&clips[0], head));
    assert!(!rotates(&clips[1], head));
    assert!(!rotates(&clips[2], head));
    for (original, quiet) in [(0,1), (3,4)] {
        assert!(rotates(&clips[original], tail));
        assert!(!rotates(&clips[quiet], tail));
    }
    assert!(rotates(&clips[5], tail), "tail_lift must still be applied");
}

#[test]
fn moving_settle_does_not_lower_standing_poses() {
    let (mut recipe, asset) = showcase("beagle");
    let hub = {
        let rig = AnimRig::from_asset(&asset, &recipe).unwrap();
        rig.spine[rig.hub]
    };
    let names = ["idle","walk","stand"].map(String::from);
    recipe.0["motion"]["clips"]["stand"] = json!({"tracks":{},"length":1});
    let original = build_clips(&asset, &recipe, Some(&names)).unwrap();
    recipe.0["motion"]["style"]["settle"] = json!(0.08);
    let moving = build_clips(&asset, &recipe, Some(&names)).unwrap();
    let hub_y = |clip: &Clip, phase: f64| gb_motion::pose_at(&asset, Some(clip), clip.duration * phase).1[hub][1];
    for phase in [0.0, 0.25, 0.5, 0.75] {
        assert_eq!(hub_y(&original[0], phase), hub_y(&moving[0], phase));
        assert_eq!(hub_y(&original[2], phase), hub_y(&moving[2], phase));
    }
    assert!(hub_y(&original[1], 0.0) - hub_y(&moving[1], 0.0) > 0.015);
    recipe.0["motion"]["clips"]["stand"]["style"] = json!({"standSettle":0.12});
    let lowered = build_clips(&asset, &recipe, Some(&names)).unwrap();
    assert!(hub_y(&moving[2], 0.0) - hub_y(&lowered[2], 0.0) > 0.015);
    assert_eq!(hub_y(&moving[1], 0.0), hub_y(&lowered[1], 0.0));
}

#[test]
fn quadruped_bases_bake_under_authored_names() {
    let (mut recipe, asset) = showcase("beagle");
    for (base, name) in [("gallop", "bound"), ("trot", "jog"), ("sniff", "scent") ] {
        recipe.0["motion"]["clips"][name] = json!({"base":base});
        let clips = build_clips(&asset, &recipe, Some(&[name.into(), base.into()])).unwrap();
        assert_eq!(clips[0].name, name);
        assert_eq!(clips[0].report["engine"], "quadruped");
        assert_eq!(clips[0].report["base"], base);
        assert_eq!(clips[0].times, clips[1].times);
        assert_eq!(clips[0].report["events"], clips[1].report["events"]);
        for &t in &clips[0].times {
            assert_eq!(gb_motion::pose_at(&asset, Some(&clips[0]), t.into()),
                gb_motion::pose_at(&asset, Some(&clips[1]), t.into()));
        }
    }
    recipe.0["motion"]["clips"]["bound"]["period"] = json!(0.5);
    let clip = build_clips(&asset, &recipe, Some(&["bound".into()])).unwrap().remove(0);
    assert!((clip.duration - 0.5).abs() < 1e-8);
    recipe.0["motion"]["clips"]["bound"]["overlay"] = json!({"body_pitch":[[0,5]]});
    let err = build_clips(&asset, &recipe, Some(&["bound".into()])).unwrap_err();
    assert!(err.to_string().contains("motion.clips.bound: overlay is not supported"), "{err:#}");
}
