use gb_core::Recipe;
use gb_parts::BoneSpec;
use gb_rig::{assemble, layout, paint::paint};
use serde_json::json;

fn overlapping() -> Recipe {
    Recipe(json!({
        "format":"globberator3js.recipe",
        "spine":[
            {"id":"a","z":-0.5,"w":0.2,"h":0.2},
            {"id":"b","z":0.0,"w":0.2,"h":0.2},
            {"id":"c","z":0.5,"w":0.2,"h":0.2}
        ],
        "body":{"part":"spine_body"},
        "clay":{"voxel":0.02,"weightFalloff":0.04},
        "parts":[{"uid":"plate","part":"blob","mirror":true,
                  "mount":{"bind":["a","b",1.0],"depth":1},
                  "params":{"bone":true,"radii":[0.1,0.12,0.15]}}]
    }))
}

#[test]
fn independent_clay_overlaps_without_sharing_vertices_or_weights() {
    let mut r = overlapping();
    let joined = assemble(&r, &Default::default()).unwrap();
    assert!(joined.skin_weight.chunks_exact(4).any(|w| w[1] > 0.0));
    r.0["parts"][0]["surface"] = json!("independent");
    // A mounted unboned detail must follow its own side's bone.
    r.0["parts"].as_array_mut().unwrap().push(json!({
        "uid":"detail","part":"blob","on":"plate",
        "params":{"offset":[0.1,0,0],"radii":[0.05,0.05,0.05]}
    }));
    r.0["skin"] = json!({"diffusion":{}, "paint":[{"op":"smooth","iterations":3}]});
    let asset = assemble(&r, &Default::default()).unwrap();
    let shells = asset.report["independentSurfaces"].as_array().unwrap();
    assert_eq!(shells.len(), 2);
    let mut end = asset.vertex_count();
    for s in shells.iter().rev() {
        let start = end - s["vertices"].as_u64().unwrap() as usize;
        let bone = asset.bone_index[s["name"].as_str().unwrap()];
        assert!(start < end);
        for v in start..end {
            assert_eq!(asset.skin_index[4 * v] as usize, bone);
            assert_eq!(asset.skin_weight[4 * v], 1.0);
        }
        for triangle in asset.indices.chunks_exact(3) {
            let in_shell = triangle
                .iter()
                .filter(|&&i| (start..end).contains(&(i as usize)))
                .count();
            assert!(in_shell == 0 || in_shell == 3);
        }
        end = start;
    }
    assert!(end > 0);
    for v in 0..end {
        for k in 0..4 {
            let b = &asset.bones[asset.skin_index[4 * v + k] as usize].name;
            assert!(!b.starts_with("plate"));
        }
    }
}

#[test]
fn continuous_clay_uses_the_host_group() {
    let mut r = overlapping();
    assert_eq!(layout(&r).unwrap().joins.len(), 2);
    r.0["parts"][0]["surface"] = json!("continuous");
    let l = layout(&r).unwrap();
    assert!(l.joins.is_empty());
    assert!(l.primitives.iter().all(|p| p.group == 0));
    r.0["parts"][0]["surface"] = json!("typo");
    assert!(layout(&r)
        .err()
        .unwrap()
        .to_string()
        .contains("plate.surface"));
}

#[test]
fn exclude_redistributes_existing_weights_and_falls_back_for_rigid_skin() {
    let bones = vec![
        BoneSpec::new("a", None, [0.; 3]),
        BoneSpec::new("b", Some("a"), [0., 1., 0.]),
        BoneSpec::new("c", Some("b"), [0., 2., 0.]),
    ];
    let bi = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i))
        .collect();
    let mut ids = [0, 1, 2, 0, 0, 0, 0, 0, 0, 1, 0, 0];
    let mut wt = [0.7, 0.2, 0.1, 0., 1., 0., 0., 0., 0.1, 0.9, 0., 0.];
    let skin = json!({"paint":[{"op":"exclude","bone":"a","to":"c","region":{"dominant":"a"}}]});
    let report = paint(&skin, &bones, &bi, &[0.; 9], &[0, 1, 2], &mut ids, &mut wt).unwrap();
    assert_eq!(report[0]["vertices"], 2);
    assert_eq!(&ids[..2], &[1, 2]);
    assert!((wt[0] - 2. / 3.).abs() < 1e-6);
    assert_eq!((ids[4], wt[4]), (2, 1.));
    assert_eq!((ids[9], wt[9]), (0, 0.1));
    for bad in [
        json!({"op":"exclude","bone":"a"}),
        json!({"op":"smooth","iterations":-1}),
        json!({"op":"smooth","region":{"dominant":"typo"}}),
    ] {
        assert!(paint(
            &json!({"paint":[bad]}),
            &bones,
            &bi,
            &[0.; 9],
            &[0, 1, 2],
            &mut ids,
            &mut wt
        )
        .is_err());
    }
}

#[test]
fn diffusion_uses_edges_and_primitive_seeds_before_paint() {
    let mut r = overlapping();
    // Two disjoint shells in a *single* SDF field. Both are close enough
    // for the default proximity weights to reach across the air gap.
    r.0["parts"][0]["mount"]["depth"] = json!(1.85);
    let base = assemble(&r, &Default::default()).unwrap();
    let plate = base.bone_index["plate_L"] as u16;
    let left = |v: usize| base.positions[v * 3] > 0.23;
    let mut count = 0;
    let mut leaked = 0;
    for v in (0..base.vertex_count()).filter(|&v| left(v)) {
        count += 1;
        if base.skin_weight[v * 4 + 1] > 0.0 {
            leaked += 1;
        }
    }
    assert!(count > 0 && leaked > 0);
    r.0["skin"] =
        json!({"diffusion":{"strength":0.0,"regions":[{"bone":"plate_L","strength":1.0}]}});
    let local = assemble(&r, &Default::default()).unwrap();
    assert_eq!(base.positions, local.positions);
    for v in 0..base.vertex_count() {
        let range = v * 4..v * 4 + 4;
        if left(v) {
            assert_eq!(local.skin_index[4 * v], plate);
            assert_eq!(local.skin_weight[4 * v], 1.);
        } else {
            assert_eq!(local.skin_weight[range.clone()], base.skin_weight[range]);
        }
    }
    r.0["skin"] =
        json!({"diffusion":{}, "paint":[{"op":"transfer","bone":"plate_L","to":"chest"}]});
    let painted = assemble(&r, &Default::default()).unwrap();
    for v in (0..base.vertex_count()).filter(|&v| left(v)) {
        assert_eq!(
            painted.skin_index[v * 4] as usize,
            painted.bone_index["chest"]
        );
    }
}

#[test]
fn connected_skin_diffuses_with_reproducible_normalized_influences() {
    let mut r = overlapping();
    r.0["skin"] = json!({"diffusion":{"anchor":1.0}});
    let locked = assemble(&r, &Default::default()).unwrap();
    r.0["skin"]["diffusion"]["anchor"] = json!(0.1);
    let smooth = assemble(&r, &Default::default()).unwrap();
    let again = assemble(&r, &Default::default()).unwrap();
    assert_eq!(smooth.skin_index, again.skin_index);
    assert_eq!(smooth.skin_weight, again.skin_weight);
    let plate = smooth.bone_index["plate_L"] as u16;
    let mut mixed = 0;
    for v in 0..smooth.vertex_count() {
        let w = &smooth.skin_weight[v * 4..v * 4 + 4];
        assert!(w.iter().all(|x| *x >= 0.0) && (w.iter().sum::<f32>() - 1.).abs() < 1e-6);
        if locked.skin_index[v * 4] == plate {
            assert_eq!(locked.skin_weight[v * 4], 1.);
            if w[1] > 0.0 {
                mixed += 1;
            }
        }
    }
    assert!(mixed > 0);
    for bad in [
        json!({"iterations":0}),
        json!({"anchor":1.25}),
        json!({"strenght":0.1}),
        json!({"regions":[{"bone":"missing"}]}),
    ] {
        r.0["skin"]["diffusion"] = bad;
        assert!(assemble(&r, &Default::default()).is_err());
    }
}

#[test]
fn authored_pivots_change_only_the_requested_head() {
    let mut r = overlapping();
    let old = assemble(&r, &Default::default()).unwrap();
    r.0["rig"] = json!({"pivots":{"plate_L":[0.17,0.02,0.01], "chest":[0.0,0.05,0.05]}});
    let a = assemble(&r, &Default::default()).unwrap();
    assert_eq!(a.positions, old.positions);
    assert_eq!(a.skin_weight, old.skin_weight);
    assert_eq!(
        a.bone("plate_L").unwrap().rest,
        [0.17, a.ground + 0.02, 0.01]
    );
    assert_eq!(a.bone("chest").unwrap().rest, [0., a.ground + 0.05, 0.05]);
    assert_eq!(
        a.bone("plate_R").unwrap().rest,
        old.bone("plate_R").unwrap().rest
    );
    assert_eq!(a.bone("head").unwrap().rest, old.bone("head").unwrap().rest);
    for bad in [
        json!({"missing":[1,2,3]}),
        json!({"root":[1,2,3]}),
        json!({"chest":[1,2]}),
    ] {
        r.0["rig"]["pivots"] = bad;
        assert!(assemble(&r, &Default::default()).is_err());
    }
}
