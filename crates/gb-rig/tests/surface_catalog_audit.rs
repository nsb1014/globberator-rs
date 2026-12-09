//! Exercise the locked surface catalog through the native evaluator and rig layout.
//! For a per-family JSONL ledger: cargo test -p gb-rig --test surface_catalog_audit -- --nocapture
use gb_core::{json as j, math::*, Recipe};
use gb_parts::library::{self, Evaluated};
use gb_rig::{layout, Layout};
use serde_json::{json, Value};
use std::fs;

fn fixture(limb: bool) -> Value {
    let mut r = json!({
        "format": "globberator3js.recipe",
        "spine": [
            {"id":"rear","y":0.6,"z":-0.7,"w":0.23,"h":0.23},
            {"id":"mid","y":0.6,"z":0.0,"w":0.23,"h":0.23},
            {"id":"front","y":0.6,"z":0.7,"w":0.23,"h":0.23}
        ],
        "body":{"part":"spine_body"},
        "clay":{"voxel":0.018},
        "parts": []
    });
    if limb {
        r["limbs"] = json!([{
            "uid":"fixture_limb","role":"arm","mount":{"bind":["mid","front",0.0],"theta":0,"depth":0.85},
            "segments":[[0.32,-0.13,0.0],[0.21,-0.13,0.07]],"radii":[0.08,0.075,0.075]
        }]);
    }
    r
}

fn make_layout(value: Value) -> Layout {
    layout(&Recipe::from_value(value).unwrap()).unwrap()
}

fn verify_geometry(id: &str, label: &str, geometry: &Evaluated) {
    assert!(geometry.prims.iter().any(|p| !p.negative), "{id} {label}: no positive geometry");
    for p in &geometry.prims {
        assert!(!p.verts.is_empty() && !p.tris.is_empty(), "{id} {label}: empty mesh");
        assert!(p.verts.iter().flatten().all(|v| v.is_finite()), "{id} {label}: non-finite position");
        assert!(p.tris.iter().flatten().all(|&i| (i as usize) < p.verts.len()), "{id} {label}: invalid index");
    }
    assert!(geometry.pivots.values().flatten().all(|v| v.is_finite()), "{id} {label}: non-finite hinge");
}

fn same_geometry(a: &Evaluated, b: &Evaluated) -> bool {
    a.pivots == b.pivots
        && a.prims.len() == b.prims.len()
        && a.prims.iter().zip(&b.prims).all(|(p, q)| {
            p.piece == q.piece && p.slot == q.slot && p.negative == q.negative
                && p.verts == q.verts && p.tris == q.tris
        })
}

fn settings(data: &Value) -> Vec<Value> {
    let mut cases = vec![json!({})];
    let discrete = j::arr(data, "discrete");
    let mut add = |v| {
        if !cases.contains(&v) {
            cases.push(v);
        }
    };
    for (name, values) in data["params"].as_object().unwrap() {
        let [lo, hi, _]: [f64; 3] = j::nums(values).try_into().unwrap();
        add(json!({name: lo}));
        add(json!({name: hi}));
        if discrete.iter().any(|d| d.as_str() == Some(name)) {
            for n in lo.min(hi).ceil() as i64..=lo.max(hi).floor() as i64 {
                add(json!({name: n as f64}));
            }
        }
    }
    for variant in j::arr(data, "variants") {
        if variant["assign"].is_object() {
            add(variant["assign"].clone());
        }
    }
    cases
}

#[test]
fn surface_catalog_evaluates_and_mounts() {
    let lock: Value = serde_json::from_str(&fs::read_to_string(library::root().join("LOCK.json")).unwrap()).unwrap();
    let mut ids: Vec<_> = lock.as_object().unwrap().keys()
        .filter_map(|path| path.strip_prefix("parts_geometry/")?.strip_suffix(".json.gz"))
        .filter(|id| library::spec(id)["attach"]["kind"] == "surface")
        .collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 269);
    let body = fixture(false);
    let limb = fixture(true);
    let body_host = make_layout(body.clone());
    let limb_host = make_layout(limb.clone());
    let mut evaluated = 0;
    for id in ids {
        let data = library::load(id).unwrap();
        let spec = library::spec(id);
        let attach = &spec["attach"];
        let default = library::evaluate(&data, &json!({})).unwrap();
        let cases = settings(&data);
        for params in &cases {
            let ev = library::evaluate(&data, params).unwrap_or_else(|e| panic!("{id} {params}: {e}"));
            verify_geometry(id, &params.to_string(), &ev);
        }
        evaluated += cases.len();

        assert_eq!(data["orient"], attach["orient"], "{id}: export orientation");
        for (name, spec_control) in spec["controls"].as_object().unwrap() {
            assert_eq!(data["params"][name], json!([spec_control["min"], spec_control["max"], spec_control["default"]]), "{id}: {name} control parity");
        }

        let base_measure = library::measure(id, &json!({})).unwrap();
        // Some older exports accept size as an instance setting but do
        // not publish family limits. Exercise two explicit sizes in that case.
        let [min_size, max_size, default_size]: [f64; 3] = j::nums(&data["params"]["size"])
            .try_into().unwrap_or([0.5, 2.0, 1.0]);
        for size in [min_size, max_size] {
            let scaled = library::measure_sized(id, &json!({"size":size}), None, true).unwrap();
            assert!((scaled.greatest - base_measure.greatest * size).abs() < 1e-8, "{id}: size {size}");
        }
        let mut unchanged = vec![];
        for (key, vals) in data["params"].as_object().unwrap() {
            if key == "size" { continue; }
            let [lo, hi, _]: [f64; 3] = j::nums(vals).try_into().unwrap();
            if lo != hi {
                let a = library::evaluate(&data, &json!({key:lo})).unwrap();
                let b = library::evaluate(&data, &json!({key:hi})).unwrap();
                if same_geometry(&a, &b) { unchanged.push(key); }
            }
        }

        let host_type = attach["host"].as_str().unwrap();
        let (base, host) = match host_type {
            "body" | "body_plan" => (&body, &body_host),
            "limb" => (&limb, &limb_host),
            other => panic!("{id}: no fixture for {other}"),
        };
        // Let runtime select published positions; body-plan mount is only
        // a neutral spine proxy, not an implementation of its chassis.
        let u = attach["default_position"]["u"].as_f64().unwrap();
        let theta = attach["default_position"]["theta"].as_f64().unwrap();
        let mut p = json!({"uid":"audit","part":id});
        if host_type == "limb" {
            p["onLimb"] = json!("fixture_limb");
        }
        let mut recipe = base.clone();
        recipe["parts"] = json!([p]);
        let assembled = layout(&Recipe::from_value(recipe).unwrap())
            .unwrap_or_else(|e| panic!("{id}: rig layout failed: {e}"));
        let fit = &assembled.fits[0];
        let part = assembled.parts.iter().find(|p| p.uid == "audit").unwrap();
        assert!(assembled.primitives.iter().any(|p| p.tag == "audit" && !p.subtract), "{id}: no positive clay");
        let expected_radius = base_measure.root_radius;
        assert_eq!(part.size, default_size, "{id}: default size");
        let inset = attach["sinks_in"]["fraction_of_root_radius"].as_f64()
            .or_else(|| data["root_inset"].as_f64()).unwrap_or(0.5);
        assert_eq!(fit["inset"], json!(inset), "{id}: inset parity");
        let (normal, tangent) = if host_type == "limb" {
            let k = (2.0 * u).floor().min(1.0) as usize;
            let left = assembled.bones.iter().find(|b| b.name == "audit_L").unwrap();
            let right = assembled.bones.iter().find(|b| b.name == "audit_R").unwrap();
            assert_eq!(left.parent.as_deref(), Some(format!("fixture_limb_{k}_L").as_str()), "{id}");
            assert_eq!(right.parent.as_deref(), Some(format!("fixture_limb_{k}_R").as_str()), "{id}");
            assert_eq!(left.position, [-right.position[0], right.position[1], right.position[2]], "{id}");
            let joints = &host.limbs.iter().find(|(key, _)| key == "fixture_limb_L").unwrap().1.joints;
            let tangent = norm(sub(joints[k + 1], joints[k]));
            let e90 = norm(sub([0.0, 1.0, 0.0], scale(tangent, tangent[1])));
            let e0 = norm(cross(e90, tangent));
            (add(scale(e0, theta.to_radians().cos()), scale(e90, theta.to_radians().sin())), tangent)
        } else {
            assert!((part.origin[2] - (-0.7 + 1.4 * u)).abs() < 1e-8, "{id}: published spine u not applied");
            let centered = matches!(attach["symmetry"].as_str(), Some("center" | "centre"));
            let paired = !centered && theta.to_radians().cos().abs() >= 1e-3;
            assert_eq!(assembled.bones.iter().any(|b| b.name == "audit_R"), paired, "{id}: default symmetry");
            ([theta.to_radians().cos(), theta.to_radians().sin(), 0.0], [0.0, 0.0, 1.0])
        };
        let carrier_dist = |at| host.primitives.iter().filter(|h| !h.subtract).map(|h| h.sdf(at)).fold(f64::INFINITY, f64::min);
        let solved_surface = add(part.origin, scale(normal, inset * expected_radius * part.size));
        if fit["notes"].as_array().unwrap().is_empty() {
            assert!(carrier_dist(solved_surface).abs() < 0.0002, "{id}: nominal theta/seat does not land on the field");
        }
        let actual = if part.anim.is_some() { part } else {
            assembled.parts.iter().find(|p| p.uid == "audit_L").unwrap()
        };
        let frame = [0, 1, 2].map(|i| j::v3(&actual.anim.as_ref().unwrap()["frame"][i]).unwrap());
        let expected_frame = library::orient_basis(attach["orient"].as_str().unwrap(), normal, tangent);
        assert!((0..3).all(|i| len(sub(expected_frame[i], frame[i])) < 1e-8), "{id}: orientation");
        let world = |p: V3| add(part.origin, scale(add(add(scale(frame[0], p[0]), scale(frame[1], p[1])), scale(frame[2], p[2])), part.size));
        let distance = |p: V3| host.primitives.iter()
            .filter(|h| !h.subtract && (host_type != "limb" || h.tag == "fixture_limb_L"))
            .map(|h| h.sdf(p)).fold(f64::INFINITY, f64::min);
        // Sample tessellated positive surfaces, not disconnected components or
        // the fused mesh. Both signs are needed for visible overlap on this fixture.
        let mut near = f64::INFINITY;
        let mut far = f64::NEG_INFINITY;
        let mut outside = 0;
        let mut total = 0;
        for mesh in default.prims.iter().filter(|p| !p.negative) {
            let samples = mesh.verts.iter().copied().chain(mesh.tris.iter().map(|&[a,b,c]| {
                scale(add(add(mesh.verts[a as usize], mesh.verts[b as usize]), mesh.verts[c as usize]), 1.0 / 3.0)
            }));
            for p in samples {
                let d = distance(world(p));
                near = near.min(d);
                far = far.max(d);
                outside += usize::from(d > 0.0);
                total += 1;
            }
        }
        assert!(near.is_finite() && far.is_finite() && total > 0, "{id}: missing fit samples");
        println!("{}", json!({
            "id":id,"cases":cases.len(),"defaultSnapped":default.snapped,"host":host_type,
            "equalEndpointControls":unchanged,"publishedSizeRange":data["params"]["size"],
            "fixture":if host_type == "body_plan" { "neutral proxy" } else { "neutral" },
            "nominalU":u,"nominalTheta":theta,"publishedSymmetry":attach["symmetry"],
            "nearestHostDistance":near,"farthestHostDistance":far,"outsideFraction":outside as f64 / total as f64,
            "fit":fit
        }));
    }
    println!("{}", json!({"surfaceFamilies":269,"evaluationCases":evaluated}));
}

#[test]
fn representative_surface_assemblies() {
    let spine = |id, theta| json!({"uid":"audit","part":id,"mirror":false,
        "mount":{"bind":["mid","front",0.35],"theta":theta,"depth":1.0}});
    let limb = |id, theta| json!({"uid":"audit","part":id,"mirror":false,
        "onLimb":"fixture_limb","at":0.55,"theta":theta});
    let host = json!({"uid":"fixture_part","part":"prims","mirror":false,
        "mount":{"bind":["mid","front",0.55],"theta":90,"depth":1.5},
        "params":{"chain":[[0,0,0],[0,0.04,0]],"shapes":[
            {"type":"ellipsoid","center":[0,0,0],"radii":[0.15,0.18,0.18],"bone":0}
        ]}});
    let mut explicit = spine("horn_sweep", 45.0);
    explicit["params"] = json!({"size": 0.8});
    explicit["scale"] = json!(1.25);
    let mut span = explicit.clone();
    span["params"] = json!({});
    span["span"] = json!(0.8);
    let cases = [
        ("native-hinge", fixture(false), json!([spine("jaws_toothed", -90.0)]), "spine", "default"),
        ("surface-dorsal", fixture(false), json!([spine("shell", 90.0)]), "spine", "default"),
        ("spine-explicit-size", fixture(false), json!([explicit]), "spine", "params"),
        ("spine-host-span", fixture(false), json!([span]), "spine", "span"),
        ("limb-native-wing", fixture(true), json!([limb("interlocking_feather_vane_patch", 90.0)]), "limb", "default"),
        ("limb-surface-suckers", fixture(true), json!([limb("suckers", -35.0)]), "limb", "default"),
        ("part-host", fixture(false), json!([host, {
            "uid":"audit","part":"horn_sweep","on":"fixture_part","offset":[0.08,0.14,0],"mirror":false
        }]), "part", "default"),
    ];
    let output = std::env::var_os("GB_SURFACE_AUDIT_ARTIFACTS").map(std::path::PathBuf::from);
    for (name, mut base, parts, mount, size_from) in cases {
        base["name"] = json!(name);
        base["parts"] = parts;
        base["scale"] = json!({"measure":"length","meters":1.0});
        let recipe = Recipe::from_value(base).unwrap();
        let asset = gb_rig::assemble(&recipe, &Default::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(asset.vertex_count() > 0 && !asset.indices.is_empty(), "{name}");
        assert!(asset.positions.iter().all(|v| v.is_finite()), "{name}");
        assert!(asset.bone("audit").is_some(), "{name}");
        let fit = &asset.report["partFits"][0];
        assert_eq!(fit["mount"], mount);
        assert_eq!(fit["sizeFrom"], size_from);
        if size_from == "span" {
            assert_eq!(fit["spanOfHost"], json!(0.8));
        }
        let owned_bones: Vec<_> = asset.bone_index.iter()
            .filter(|(b, _)| b.as_str() == "audit" || b.starts_with("audit_")).map(|(_, &i)| i as u16).collect();
        let feature_vertices = asset.skin_index.chunks_exact(4).zip(asset.skin_weight.chunks_exact(4))
            .filter(|(i, w)| i.iter().zip(w.iter()).any(|(i,w)| owned_bones.contains(i) && *w > 0.5)).count();
        println!("{}", json!({"assembly":name,"vertices":asset.vertex_count(),"featureDominantVertices":feature_vertices,"fit":fit}));
        if let Some(dir) = &output {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(format!("{name}.json")), serde_json::to_string_pretty(&recipe.0).unwrap()).unwrap();
            write_sections(dir, name, &asset.layout);
        }
    }
}

fn write_sections(dir: &std::path::Path, name: &str, layout: &Layout) {
    use gb_clay::{smin, Prim, OUTSIDE};
    use std::fmt::Write;
    let (part, host): (Vec<_>, Vec<_>) = layout.primitives.iter().partition(|p| p.tag == "audit");
    let field = |set: &[&Prim], p| set.iter().filter(|q| q.bounds.contains(p, q.blend + 0.01))
        .fold(OUTSIDE as f64, |f, q| {
            let d = q.sdf(p);
            if q.subtract { -smin(-f, d, q.blend) } else { smin(f, d, q.blend) }
        });
    let pivot = layout.parts.iter().find(|p| p.uid == "audit").unwrap().origin;
    let mut svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="540" height="210" viewBox="0 0 540 210"><rect width="540" height="210" fill="white"/>"#);
    for (i, axes, title) in [(0, [2,1], "YZ"), (1, [0,1], "XY"), (2, [0,2], "XZ")] {
        for y in 0..90 {
            for x in 0..90 {
                let mut at = pivot;
                at[axes[0]] += (x as f64 - 45.0) * 0.007;
                at[axes[1]] -= (y as f64 - 45.0) * 0.007;
                let color = match (field(&host, at) < 0.0, field(&part, at) < 0.0) {
                    (true, true) => "#a864ad", (true, false) => "#a6abb7",
                    (false, true) => "#0e918c", _ => continue,
                };
                write!(svg, r#"<rect x="{}" y="{}" width="2" height="2" fill="{}"/>"#, 180 * i + 2 * x, 2 * y, color).unwrap();
            }
        }
        write!(svg, r#"<circle cx="{}" cy="90" r="2" fill="black"/><text x="{}" y="194" font-size="12">{}</text>"#, 180 * i + 90, 180 * i + 5, title).unwrap();
    }
    svg.push_str(r#"<text x="5" y="208" font-size="12">Gray: host | Teal: feature | Purple: overlap | Dot: placement origin</text></svg>"#);
    fs::write(dir.join(format!("{name}-sections.svg")), svg).unwrap();
}
