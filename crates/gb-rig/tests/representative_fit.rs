//! Rest-fit checks on dimensioned carriers, separate from the neutral catalog survey.
use gb_clay::Prim;
use gb_core::{math::*, Recipe};
use gb_rig::layout;
use serde_json::{json, Value};
use std::{fs, path::Path};

const SITE: &str = "feature";
const TIP: &str = "carrier_tip";

fn body(width: [f64; 3], height: [f64; 3]) -> Value {
    let stations: Vec<_> = ["rear", "mid", "front"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            json!({"id": id, "y":0.65, "z":(i as f64-1.0)*0.7,
                             "w":width[i], "h":height[i]})
        })
        .collect();
    json!({"format":"globberator3js.recipe", "spine":stations,
           "body":{"part":"spine_body"}, "clay":{"voxel":0.005}})
}

fn distance(prims: &[Prim], at: V3) -> f64 {
    let solid = prims
        .iter()
        .filter(|p| !p.subtract)
        .map(|p| p.sdf(at))
        .fold(f64::INFINITY, f64::min);
    let cuts = prims
        .iter()
        .filter(|p| p.subtract)
        .map(|p| p.sdf(at))
        .fold(f64::INFINITY, f64::min);
    solid.max(-cuts)
}

struct Built {
    carrier: Vec<Prim>,
    feature: Vec<Prim>,
    bounds: [V3; 2],
}

impl Built {
    fn new(recipe: &Value, host_tag: Option<&str>, feature_tag: &str) -> Self {
        let lay = layout(&Recipe::from_value(recipe.clone()).unwrap()).unwrap();
        let (feature, others): (Vec<_>, _) = lay
            .primitives
            .into_iter()
            .partition(|p| p.tag == feature_tag);
        let carrier: Vec<_> = others
            .into_iter()
            .filter(|p| host_tag.is_none_or(|tag| p.tag == tag))
            .collect();
        assert!(!carrier.is_empty());
        let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for p in feature.iter().filter(|p| !p.subtract) {
            for axis in 0..3 {
                bounds[0][axis] = bounds[0][axis].min(p.bounds.min[axis]);
                bounds[1][axis] = bounds[1][axis].max(p.bounds.max[axis]);
            }
        }
        assert!(bounds.iter().flatten().all(|x| x.is_finite()));
        Self {
            carrier,
            feature,
            bounds,
        }
    }

    // Local occupancy inside the feature's own AABB, with cuts applied.
    // "Exposed" and "overlap" are not connectivity or animation guarantees.
    fn occupancy(&self) -> [usize; 2] {
        let mut out = [0, 0];
        for x in 0..21 {
            for y in 0..21 {
                for z in 0..21 {
                    let at = lerp3_grid(self.bounds, [x, y, z], 21.0);
                    if distance(&self.feature, at) < -0.0001 {
                        out[usize::from(distance(&self.carrier, at) > 0.0001)] += 1;
                    }
                }
            }
        }
        out
    }
}

fn lerp3_grid(bounds: [V3; 2], ijk: [usize; 3], count: f64) -> V3 {
    [0, 1, 2].map(|i| lerp(bounds[0][i], bounds[1][i], (ijk[i] as f64 + 0.5) / count))
}

// Fixed view and pixel scale within each before/after pair; nine parallel
// cuts so a centered plane doesn't hide a paired or off-center feature.
fn sections(path: &Path, a: &Built, b: &Built, axes: [usize; 3]) {
    let [x, y, cut] = axes;
    let mut bounds = [[0.0; 3]; 2];
    for i in 0..3 {
        bounds[0][i] = a.bounds[0][i].min(b.bounds[0][i]);
        bounds[1][i] = a.bounds[1][i].max(b.bounds[1][i]);
    }
    let span = (bounds[1][x] - bounds[0][x]).max(bounds[1][y] - bounds[0][y]) * 1.12;
    for axis in [x, y] {
        let center = (bounds[0][axis] + bounds[1][axis]) * 0.5;
        bounds[0][axis] = center - span * 0.5;
        bounds[1][axis] = center + span * 0.5;
    }
    const N: usize = 144;
    const GAP: usize = 4;
    let (w, h) = (3 * N + 2 * GAP, 6 * N + 5 * GAP);
    let mut raw = vec![255; w * h * 3];
    for (variant, asset) in [a, b].into_iter().enumerate() {
        for slice in 0..9 {
            for py in 0..N {
                for px in 0..N {
                    let mut at = [0.0; 3];
                    at[x] = lerp(bounds[0][x], bounds[1][x], (px as f64 + 0.5) / N as f64);
                    at[y] = lerp(bounds[1][y], bounds[0][y], (py as f64 + 0.5) / N as f64);
                    at[cut] = lerp(bounds[0][cut], bounds[1][cut], (slice as f64 + 0.5) / 9.0);
                    let color = match (
                        distance(&asset.carrier, at) < 0.0,
                        distance(&asset.feature, at) < 0.0,
                    ) {
                        (true, false) => [155, 162, 169],
                        (true, true) => [170, 89, 45],
                        (false, true) => [44, 130, 172],
                        (false, false) => [245, 247, 248],
                    };
                    let offset = 3
                        * (((variant * 3 + slice / 3) * (N + GAP) + py) * w
                            + (slice % 3) * (N + GAP)
                            + px);
                    raw[offset..offset + 3].copy_from_slice(&color);
                }
            }
        }
    }
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend(raw);
    fs::write(path, ppm).unwrap();
}

fn compare(
    name: &str,
    mut base: Value,
    patch: impl Fn(&mut Value),
    host: Option<&str>,
    tag: &str,
    axes: [usize; 3],
) -> [[usize; 2]; 2] {
    let default = Built::new(&base, host, tag);
    let before = default.occupancy();
    if let Ok(out) = std::env::var("GB_REPRESENTATIVE_FIT_OUT") {
        fs::write(
            Path::new(&out).join(format!("{name}-default.json")),
            serde_json::to_vec_pretty(&base).unwrap(),
        )
        .unwrap();
    }
    patch(&mut base);
    let recipe = Built::new(&base, host, tag);
    let after = recipe.occupancy();
    println!("{name}: overlap/exposed: {before:?} -> {after:?}");
    if let Ok(out) = std::env::var("GB_REPRESENTATIVE_FIT_OUT") {
        fs::write(
            Path::new(&out).join(format!("{name}-adjusted.json")),
            serde_json::to_vec_pretty(&base).unwrap(),
        )
        .unwrap();
        sections(
            &Path::new(&out).join(format!("{name}.ppm")),
            &default,
            &recipe,
            axes,
        );
    }
    [before, after]
}

#[test]
fn fit_dorsal_rail_and_lateral_socket() {
    for (index, (w, h)) in [(0.11, 0.09), (0.21, 0.15)].into_iter().enumerate() {
        let mut base = body([w * 0.7, w, w * 0.82], [h, h, h]);
        base["parts"] = json!([{"uid":SITE,"part":"crest_dorsal","mirror":false}]);
        let [before, after] = compare(
            &format!("dorsal-rail-{index}"),
            base,
            |r| r["parts"][0]["inset"] = json!(0.04),
            None,
            SITE,
            [2, 1, 0],
        );

        assert!(after[0] > 0 && after[1] > 0);
        if index == 1 {
            assert_eq!(before[1], 0, "deep crest seat buries the spine row");
        }

        let mut base = body([w; 3], [h; 3]);
        base["parts"] = json!([{"uid":SITE,"part":"antenniform_feeling_leg","mirror":false}]);
        // Recreate the old card explicitly for a matched comparison.
        base["parts"][0]["mount"] = json!({"bind":["mid","front",0.0],"theta":90,"depth":1});
        base["parts"][0]["inset"] = json!(0.5);
        let [before, after] = compare(
            &format!("lateral-socket-{index}"),
            base.clone(),
            |r| {
                let p = r["parts"][0].as_object_mut().unwrap();
                p.remove("mount");
                p.remove("inset");
            },
            None,
            SITE,
            [0, 2, 1],
        );
        assert_eq!(before[0], 0, "old dorsal site detached the socket");
        assert!(
            after[0] > 0 && after[1] > 0,
            "lateral root must overlap and project"
        );
        base["parts"] = json!([{"uid":SITE,"part":"antenniform_feeling_leg"}]);
        let lay = layout(&Recipe::from_value(base).unwrap()).unwrap();
        for (side, suffix) in [(1.0, "_L"), (-1.0, "_R")] {
            let part = lay
                .parts
                .iter()
                .find(|p| p.uid == format!("{SITE}{suffix}"))
                .unwrap();
            assert!((part.origin[0] - w * side).abs() < 1e-5);
            assert!((part.origin[1] - 0.65).abs() < 1e-8);
        }
    }
}

#[test]
fn fit_cups_and_digging_tip() {
    for (index, radius) in [0.045, 0.077].into_iter().enumerate() {
        let mut base = body([0.14; 3], [0.11; 3]);
        base["limbs"] = json!([{"uid":"carrier","role":"arm","mirror":false,
            "mount":{"bind":["mid","front",0.05],"theta":0,"depth":0.8},
            "segments":[[0.39,0.0,0.04],[0.39,0.0,0.04]], "radii":[radius,radius,radius*0.67]}]);
        base["parts"] = json!([{"uid":SITE,"part":"suckers","onLimb":"carrier","mirror":false}]);
        let [before, after] = compare(
            &format!("cups-{index}"),
            base,
            |r| {
                r["parts"][0]["theta"] = json!(-90);
                r["parts"][0]["at"] = json!(0.28);
                r["parts"][0]["inset"] = json!(if index == 0 { 0.2 } else { 0.05 });
            },
            Some("carrier"),
            SITE,
            [0, 1, 2],
        );
        assert_eq!(
            before[0], 0,
            "legacy inset pushed the strip through the arm"
        );
        assert!(after[0] > 0 && after[1] > 0);
    }
    for (index, radius) in [0.017, 0.034].into_iter().enumerate() {
        let mut base = body([0.12; 3], [0.10; 3]);
        base["limbs"] = json!([{"uid":"carrier","role":"foreleg","mirror":false,
            "mount":{"bind":["mid","front",0.25],"theta":-35,"depth":0.66},
            "segments":[[0.09,-0.14,-0.03],[0.07,-0.12,0.04]],
            "radii":[radius*1.65,radius*1.25,radius],
            "tip":{"part":"burrowing_forefoot"}}]);
        let [before, after] = compare(
            &format!("digging-tip-{index}"),
            base,
            |r| r["limbs"][0]["tip"]["fit"] = json!({"length":0.35}),
            Some("carrier"),
            TIP,
            [2, 1, 0],
        );
        assert!(
            after[0] > 0 && after[1] > before[1],
            "tip should gain exposed form without losing its seat"
        );
    }
}

/// Optional second-pass screen of the historical flags, without freezing
/// today's catalog IDs into the test. A profile pair preserves the card's
/// nominal site, native frame and size, but brackets the local width/height
/// and curvature instead of reusing the original constant round spine.
#[test]
#[ignore = "requires GB_FIT_BASELINE_LOG from the pre-follow-up catalog sweep"]
fn rescreen_neutral_flags() {
    let path = std::env::var("GB_FIT_BASELINE_LOG").expect("provide a pre-follow-up neutral log");
    let log = fs::read_to_string(path).unwrap();
    let rows: Vec<Value> = log
        .lines()
        .filter(|line| line.starts_with('{'))
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|row: &Value| matches!(row["outsideFraction"].as_f64(), Some(0.0 | 1.0)))
        .collect();
    assert_eq!(rows.len(), 91, "expected original PR #2 neutral flags");
    let mut counts = [0; 3];
    for row in rows {
        let id = row["id"].as_str().unwrap();
        let host = row["host"].as_str().unwrap();
        let u = row["nominalU"].as_f64().unwrap();
        let theta = row["nominalTheta"].as_f64().unwrap();
        let plan = match host {
            "limb" => "round-tapered-limb",
            "body_plan" => "flattened-sole-proxy",
            "body" if u >= 0.85 => "tapered-head",
            "body" if u <= 0.25 => "tapered-caudal",
            "body" if theta < -45.0 => "ventral-body",
            "body" => "elliptic-trunk",
            _ => panic!("unsupported host {host}"),
        };
        let mut probes = Vec::new();
        let mut profiles = Vec::new();
        for variant in 0..2 {
            let dimension = if variant == 0 { 0.65 } else { 1.35 };
            let dims = match plan {
                "tapered-head" => ([0.20, 0.18, 0.075], [0.16, 0.17, 0.09]),
                "tapered-caudal" => ([0.046, 0.10, 0.18], [0.039, 0.085, 0.12]),
                "flattened-sole-proxy" => ([0.16, 0.23, 0.16], [0.034, 0.048, 0.034]),
                "ventral-body" => ([0.14, 0.21, 0.18], [0.08, 0.12, 0.10]),
                _ => ([0.13, 0.19, 0.15], [0.10, 0.13, 0.12]),
            };
            let w = dims.0.map(|v| v * dimension);
            let h = dims.1.map(|v| v * dimension);
            let mut recipe = body(w, h);
            recipe["clay"]["voxel"] = json!(0.009);
            recipe["parts"] = json!([{"uid":SITE,"part":id,"mirror":false}]);
            let limb = host == "limb";
            let mut radii = None;
            if limb {
                recipe["parts"][0]["onLimb"] = json!("carrier");
                let r = [0.09, 0.065, 0.04].map(|v| dimension * v);
                radii = Some(r);
                recipe["limbs"] = json!([{"uid":"carrier","role":"arm","mirror":false,
                    "mount":{"bind":["mid","front",0.12],"theta":0,"depth":0.8},
                    "segments":[[0.39,-0.09,0.04],[0.39,-0.09,0.04]], "radii":r}]);
            }
            profiles.push(json!({"halfWidths":w,"halfHeights":h,"radii":radii}));
            let scoped_host = limb.then_some("carrier");
            probes.push(Built::new(&recipe, scoped_host, SITE).occupancy());
        }
        let mixed = probes.iter().filter(|p| p[0] > 0 && p[1] > 0).count();
        counts[mixed] += 1;
        println!(
            "{}",
            json!({"id":id,"proxy":plan,"baseSign":row["outsideFraction"],
            "profiles":profiles,"thin":probes[0],"wide":probes[1]})
        );
    }
    println!(
        "{}",
        json!({"neitherMixed":counts[0],"oneMixed":counts[1],"bothMixed":counts[2]})
    );
}
