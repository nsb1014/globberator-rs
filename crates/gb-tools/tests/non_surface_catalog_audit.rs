//! Native audit of locked tip, limb, and core exports. Set `GB_NON_SURFACE_AUDIT_OUT`
//! to an existing directory to save per-family JSON and representative renders.
use gb_core::{math::*, Recipe};
use gb_parts::library;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

fn control_cases(data: &Value) -> Vec<(String, Value)> {
    let mut cases = vec![("default".into(), json!({}))];
    for (name, range) in data["params"].as_object().unwrap() {
        let lo = range[0].as_f64().unwrap();
        let hi = range[1].as_f64().unwrap();
        let discrete = data["discrete"].as_array().unwrap().iter().any(|d| d == name);
        let values = if discrete {
            (lo.ceil() as i64..=hi.floor() as i64)
                .map(|n| n as f64)
                .collect::<Vec<_>>()
        } else { vec![lo, hi] };
        for val in values {
            cases.push((format!("{name}={val}"), json!({name: val})));
        }
    }
    for (i, v) in data["variants"].as_array().unwrap().iter().enumerate() {
        if v["assign"].as_object().is_some_and(|a| !a.is_empty()) {
            cases.push((format!("variant:{i}"), v["assign"].clone()));
        }
    }
    cases
}

fn fixture(id: &str, kind: &str, params: Value) -> Recipe {
    let (role, segments) = match kind {
        "foot" => ("foreleg", json!([[0.02,-0.22,-0.045],[0.01,-0.24,0.04]])),
        "hand" if id.contains("tail") || id.ends_with("telson_spike") || id == "stinger" =>
            ("tail", json!([[0.06,0.02,-0.20],[0.03,-0.02,-0.20]])),
        _ => ("arm", json!([[0.17,-0.1,0.05],[0.16,-0.03,0.05]])),
    };
    Recipe::from_value(json!({
      "format": "globberator3js.recipe", "name": id,
      "spine": [
        {"id":"rear", "y":0.52, "z":-0.37, "w":0.12, "h":0.1},
        {"id":"mid", "y":0.52, "z":0.0, "w":0.13, "h":0.12},
        {"id":"front", "y":0.52, "z":0.38, "w":0.11, "h":0.09}
      ],
      "body":{"part":"spine_body"},
      "limbs":[{
        "uid":"fixture", "role":role, "mirror":true,
        "mount":{"bind":["mid","front",0.4],"theta":-35,"depth":0.67},
        "segments":segments,"radii":[0.062,0.044,0.034],
        "tip":{"part":id,"params":params}
      }],
      "clay":{"voxel":0.01}
    })).unwrap()
}

fn tip_sample(id: &str, kind: &str, params: Value) -> Value {
    let recipe = fixture(id, kind, params);
    let lay = gb_rig::layout(&recipe).unwrap_or_else(|e| panic!("{id}/{kind}: {e}"));
    assert_eq!(lay.limbs.len(), 2, "{id}/{kind}");
    let left = &lay.limbs[0].1;
    let right = &lay.limbs[1].1;
    let end = *left.joints.last().unwrap();
    let opposite = *right.joints.last().unwrap();
    assert!(len(sub([-end[0],end[1],end[2]], opposite)) < 1e-9, "{id}/{kind}");
    let legacy = id == "paw_digitigrade";
    let tag = if legacy { "paw_L" } else { "fixture_tip" };
    let host: Vec<_> = lay.primitives.iter().filter(|p| p.tag == "fixture_L" && !p.subtract).collect();
    let tips: Vec<_> = lay.primitives.iter().filter(|p| p.tag == tag &&
        p.bone_name().is_some_and(|n| n.ends_with("_L"))).collect();
    assert!(!tips.is_empty(), "{id}/{kind}: no placed clay");
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in tips.iter().filter(|p| !p.subtract) {
        for i in 0..3 { lo[i] = lo[i].min(p.bounds.min[i]); hi[i] = hi[i].max(p.bounds.max[i]); }
    }
    assert!(lo.into_iter().chain(hi).all(f64::is_finite), "{id}/{kind}");
    let mut seat_samples = 0;
    let mut visible_samples = 0;
    let mut probe = |p| {
        let d = tips.iter().filter(|q| !q.subtract).map(|q| q.sdf(p)).fold(f64::INFINITY, f64::min);
        let negative = tips.iter().any(|q| q.subtract && q.sdf(p) < 0.0);
        if d < 0.0 && !negative {
            if host.iter().any(|q| q.sdf(p) < 0.0) { seat_samples += 1; }
            else { visible_samples += 1; }
        }
    };
    // Target the socket separately so long tips don't hide narrow overlaps in the bbox grid.
    for i in -3..=3 { for j in -3..=3 { for k in -3..=3 {
        probe(add(end, [i as f64 * 0.009,j as f64 * 0.009,k as f64 * 0.009]));
    }}}
    for i in 0..9 { for j in 0..9 { for k in 0..9 {
        let ix = [i,j,k];
        probe([0,1,2].map(|a| lo[a] + (ix[a] as f64 + 0.5) * (hi[a] - lo[a]) / 9.0));
    }}}
    let fit = lay.fits.first();
    if !legacy {
        let fit = fit.expect("missing tip fit");
        assert_eq!(fit["part"], id);
        assert_eq!(fit["socketKind"], kind);
        let bone = lay.bones.iter().find(|b| b.name == "fixture_tip_L").unwrap();
        assert_eq!(bone.parent.as_deref(), left.bones.last().map(String::as_str));
    }
    json!({"socket":kind,"fit":fit,"bounds":[lo,hi],"overlapProbes":seat_samples,
        "exposedProbes":visible_samples,"contacts":left.contacts.len()})
}

fn snapshot(out: &Path, id: &str, kind: &str, fit_length: Option<f64>) {
    use gb_tools::render::{render_views, RenderArgs, Source};
    let mut recipe = fixture(id, kind, json!({}));
    let dest = if let Some(length) = fit_length {
        recipe.0["limbs"][0]["tip"]["fit"] = json!({"length":length});
        out.join(format!("{id}_fit"))
    } else { out.join(id) };
    let src = Source::from_recipe(&recipe, None, true).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    let args = RenderArgs { views: vec!["side".into(), "front".into(), "part:fixture".into()],
        width: 384, height: 300, ..Default::default() };
    render_views(&src, &dest, &args, "rest").unwrap();
    let candidates = if matches!(id, "hand_pincer" | "claws") { ["reach", "idle"] } else { ["walk", "idle"] };
    if let Some(clip) = candidates.iter().find(|n| src.clip_names().iter().any(|s| s == **n)) {
        let frames = RenderArgs { views: vec!["part:fixture".into()], clip: Some((*clip).into()), frames: 6, ..args };
        render_views(&src, &dest, &frames, clip).unwrap();
    }
    let Source::Asset { asset, clips } = src else { unreachable!() };
    write_tip_sections(&dest.join("sections.svg"), &asset.layout, id);
    let rig = gb_motion::anim::rig::AnimRig::from_asset(&asset, &recipe).unwrap();
    let report = json!({"meshVertices":asset.vertex_count(),"clips":clips.iter().map(|c| &c.name).collect::<Vec<_>>(),
        "stances":rig.limbs.iter().map(|l| &l.stance).collect::<Vec<_>>(),"fit":asset.layout.fits});
    std::fs::write(dest.join("diagnostics.json"), serde_json::to_vec_pretty(&report).unwrap()).unwrap();
}

// Slice the same clay fields used for assembly, rather than interpreting a projected silhouette.
// Blue = limb, green = tip, orange = material shared across the socket.
fn write_tip_sections(out: &Path, layout: &gb_rig::Layout, id: &str) {
    use std::fmt::Write;
    let end = *layout.limbs[0].1.joints.last().unwrap();
    let tag = if id == "paw_digitigrade" { "paw_L" } else { "fixture_tip" };
    let host: Vec<_> = layout.primitives.iter().filter(|p| p.tag == "fixture_L" && !p.subtract).collect();
    let tip: Vec<_> = layout.primitives.iter().filter(|p| p.tag == tag &&
        p.bone_name().is_some_and(|n| n.ends_with("_L"))).collect();
    let extent = tip.iter().filter(|p| !p.subtract).flat_map(|p| [p.bounds.min,p.bounds.max])
        .flat_map(|point| sub(point, end).map(f64::abs)).fold(0.07, f64::max) * 1.15;
    let mut svg = "<svg xmlns='http://www.w3.org/2000/svg' width='480' height='278' viewBox='0 0 480 278'><rect width='480' height='278' fill='#f5f5f5'/>".to_string();
    for (panel, h_axis) in [2,0].into_iter().enumerate() {
        let x0 = 240 * panel;
        for y in 0..80 {
            for x in 0..80 {
                let mut p = end;
                p[h_axis] += extent * ((x as f64 + 0.5)/40.0 - 1.0);
                p[1] += extent * (1.0 - (y as f64 + 0.5)/40.0);
                let h = host.iter().any(|q| q.sdf(p) < 0.0);
                let t = tip.iter().any(|q| !q.subtract && q.sdf(p) < 0.0) &&
                    !tip.iter().any(|q| q.subtract && q.sdf(p) < 0.0);
                let fill = match (h,t) {
                    (true,true) => "#bb5120", (true,false) => "#496ca3", (false,true) => "#43885e",
                    (false,false) => continue
                };
                write!(svg,"<rect x='{}' y='{}' width='3' height='3' fill='{fill}'/>", x0+3*x,3*y).unwrap();
            }
        }
        let label = if h_axis == 2 { "side at socket X" } else { "front at socket Z" };
        write!(svg,"<circle cx='{}' cy='120' r='2' fill='#222'/><text x='{}' y='255' font-size='12'>{label}</text>",x0+120,x0+7).unwrap();
    }
    svg.push_str("<text x='7' y='273' font-size='12'>Blue: limb; green: tip; orange: overlap; dot: socket center</text></svg>");
    std::fs::write(out, svg).unwrap();
}

#[test]
fn non_surface_catalog_native_audit() {
    let root = library::root();
    let lock: BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(root.join("LOCK.json")).unwrap()).unwrap();
    let mut counts = BTreeMap::new();
    let mut rows = Vec::new();
    let mut card_count = 0;
    for key in lock.keys().filter(|k| k.starts_with("parts/") && k.ends_with(".json")) {
        let id = key.trim_start_matches("parts/").trim_end_matches(".json");
        let card = library::spec(id);
        let data = library::load(id).unwrap();
        let kind = card["attach"]["kind"].as_str().unwrap();
        assert_eq!(data["attach"], kind, "{id}");
        assert_eq!(data["orient"], card["attach"]["orient"], "{id}");
        let controls = card["controls"].as_object().unwrap();
        assert_eq!(data["params"].as_object().unwrap().len(), controls.len(), "{id}");
        for (k, v) in controls {
            for (i, key) in ["min","max","default"].iter().enumerate() {
                assert_eq!(v[key].as_f64(), data["params"][k][i].as_f64(), "{id}/{k}/{key}");
            }
        }
        card_count += 1;
        if kind == "surface" { continue; }
        *counts.entry(kind.to_string()).or_insert(0) += 1;
        let cases = control_cases(&data);
        let mut evaluated = Vec::new();
        for (name, params) in &cases {
            let ev = library::evaluate(&data, params).unwrap_or_else(|e| panic!("{id}/{name}: {e}"));
            assert!(ev.prims.iter().any(|p| !p.negative && !p.tris.is_empty()), "{id}/{name}");
            for p in &ev.prims {
                assert!(p.verts.iter().flatten().all(|x| x.is_finite()), "{id}/{name}");
                assert!(p.tris.iter().flatten().all(|&i| (i as usize) < p.verts.len()), "{id}/{name}");
            }
            let m = library::measure_sized(id, params, None, true).unwrap();
            assert!(m.greatest.is_finite() && m.greatest > 0.0, "{id}/{name}");
            evaluated.push(json!({"case":name,"extents":m.extents,"prims":ev.prims.len(),"snapped":ev.snapped}));
        }
        let fits = if kind == "tip" {
            assert_eq!(card["attach"]["socket_kinds"], data["mount"]["kinds"], "{id}");
            assert_eq!(card["attach"]["reference_radius"], data["mount"]["radius"], "{id}");
            data["mount"]["kinds"].as_array().unwrap().iter().map(|k| tip_sample(id, k.as_str().unwrap(), json!({}))).collect()
        } else {
            // The locked data is a sculpt and can be evaluated; its advertised recipe
            // slot is not a library constructor. Exercise that slot to check the limit.
            let mut r = fixture("foot_hoof", "foot", json!({}));
            if kind == "core" { r.0["body"]["part"] = json!(id); }
            else { r.0["limbs"][0]["generator"] = json!(id); }
            let e = gb_rig::layout(&r).err().expect("advertised slot now supported; extend audit");
            assert!(e.to_string().contains(id), "{id}: {e}");
            vec![json!({"unsupportedAs":kind,"reason":e.to_string()})]
        };
        rows.push(json!({"id":id,"kind":kind,"evaluated":evaluated,"defaultFixtures":fits}));
    }
    assert_eq!(card_count, 328);
    assert_eq!(counts, BTreeMap::from([("core".into(),4),("limb".into(),15),("tip".into(),40)]));
    println!("Locked cards {card_count}; non-surface families {counts:?}; evaluated cases {}",
        rows.iter().map(|r| r["evaluated"].as_array().unwrap().len()).sum::<usize>());
    if let Some(out) = std::env::var_os("GB_NON_SURFACE_AUDIT_OUT") {
        let out = Path::new(&out);
        std::fs::write(out.join("non-surface.json"), serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
        for (id, kind) in [("foot_hoof","foot"), ("paw_digitigrade","foot"), ("burrowing_forefoot","foot"), ("hand_pincer","hand"), ("crustacean_tail_fan","hand"), ("claws","hand")] {
            snapshot(out, id, kind, None);
        }
        snapshot(out, "burrowing_forefoot", "foot", Some(0.35));
    }
}


#[test]
fn library_tip_socket_selection_and_fit() {
    // This dual-socket part advertises foot first; an arm must still use a hand frame.
    for kind in ["foot", "hand"] {
        let fit = tip_sample("claws", kind, json!({}));
        assert_eq!(fit["fit"]["socketKind"], kind);
    }
    let mut r = fixture("claws", "foot", json!({}));
    r.0["limbs"][0]["family"] = json!("arm_grasping");
    let lay = gb_rig::layout(&r).unwrap();
    assert_eq!(lay.fits[0]["socketKind"], "hand");
    let lit = lay.limbs[0].1.joints.as_slice();
    let segment = sub(lit[lit.len() - 1], lit[lit.len() - 2]);
    let end = *lit.last().unwrap();
    let basis = library::tip_frame("hand", segment);
    let placement = library::Placement { uid: "fixture_tip", suffix: "_L", side: 1.0,
        origin: end, basis, host_bone: "fixture_end_L", cell: 0.0075, seated: Some(0.08) };
    let expected = library::place("claws", &placement, &json!({}), None, 0.034 / 0.08).unwrap();
    let actual: Vec<_> = lay.primitives.iter().filter(|p| p.tag == "fixture_tip"
        && p.bone_name().is_some_and(|n| n.ends_with("_L"))).collect();
    assert_eq!(actual.len(), expected.primitives.len());
    for (a, e) in actual.iter().zip(expected.primitives) {
        assert!(len(sub(a.bounds.min,e.bounds.min)) < 1e-9);
        assert!(len(sub(a.bounds.max,e.bounds.max)) < 1e-9);
    }

    let mut r = fixture("foot_hoof", "foot", json!({}));
    r.0["limbs"][0]["tip"]["fit"] = json!({"length": 0.21});
    let lay = gb_rig::layout(&r).unwrap();
    assert_eq!(lay.fits[0]["sizeFrom"], "fit");
    assert_eq!(lay.fits[0]["lengthOfLimb"].as_f64(), Some(0.21));
    for invalid in [json!(0), json!(-0.2), json!("wide")] {
        r.0["limbs"][0]["tip"]["fit"] = json!({"width": invalid});
        let err = gb_rig::layout(&r).err().expect("malformed tip.fit accepted");
        assert!(err.to_string().contains("tip.fit.width must be a positive number"));
    }
}

#[test]
fn library_tip_stance_precedes_limb_family_but_not_explicit_stance() {
    let mut r = fixture("foot_hoof", "foot", json!({}));
    r.0["limbs"][0]["family"] = json!("leg_plantigrade");
    let stance = |r: &Recipe| {
        let asset = gb_rig::assemble(r, &gb_rig::AssembleOptions { voxel: Some(0.02), ..Default::default() }).unwrap();
        let rig = gb_motion::anim::rig::AnimRig::from_asset(&asset, r).unwrap();
        rig.limbs[0].stance.clone().unwrap()
    };
    assert_eq!(stance(&r), "unguligrade");
    r.0["limbs"][0]["stance"] = json!("digitigrade");
    assert_eq!(stance(&r), "digitigrade");
}

#[test]
fn legacy_paw_accepts_both_published_and_boolean_dewclaw() {
    let paw_primitives = |dewclaw| {
        let recipe = fixture("paw_digitigrade", "foot", json!({"dewclaw": dewclaw}));
        let lay = gb_rig::layout(&recipe).unwrap();
        lay.primitives.iter().filter(|p| p.tag == "paw_L").count()
    };
    let without = paw_primitives(json!(0));
    assert_eq!(without, paw_primitives(json!(false)));
    assert_eq!(without + 1, paw_primitives(json!(1)));
    assert_eq!(without + 1, paw_primitives(json!(true)));
}
