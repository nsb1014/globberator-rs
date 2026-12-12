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
