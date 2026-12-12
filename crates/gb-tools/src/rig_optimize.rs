//! Shape-preserving search over skin diffusion and pivot positions.
//! Hold the original ROM poses constant for fair comparison, then check
//! the winning recipe again with its own joint frames and bend limits.
use crate::{
    diag,
    optimize::check_anatomy,
    render::joint_camera,
    rom::{self, Joint},
};
use anyhow::{ensure, Context, Result};
use gb_core::{math::*, Recipe};
use gb_motion::{pose_at, skin_vertices, Clip};
use gb_render::{contact_sheet, from_asset, render, Options};
use gb_rig::Asset;
use rayon::prelude::*;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
struct Score {
    volume: f64,
    fold: f64,
    stretch: f64,
}

impl Score {
    fn cost(self) -> f64 {
        self.volume + 3.0 * self.fold + self.stretch
    }

    // Reject improvements achieved by moving the problem to another joint or
    // exchanging one defect for a much worse one. Units are fractions.
    fn safe(self, old: Self) -> bool {
        self.volume <= old.volume + 0.01
            && self.fold <= old.fold + 0.005
            && self.stretch <= old.stretch + 0.01
            && self.cost() <= old.cost() + 0.01
    }
}

type Scores = BTreeMap<String, Score>;

fn point(p: &[f32], i: usize) -> V3 {
    [p[3 * i] as f64, p[3 * i + 1] as f64, p[3 * i + 2] as f64]
}

// Evaluate in fixed triangle order. Volume uses the entire mesh. Fold and
// strain concern the blend zone, including hard seams with unlike weights.
fn pose_score(asset: &Asset, posed: &[f32], j: &Joint, pose: usize, weights: &[f64]) -> Score {
    let (axis, angle) = j.poses[pose];
    let (mut volume, mut area, mut bad, mut strain) = (0., 0., 0., 0.);
    for t in asset.indices.chunks_exact(3) {
        let ids = [t[0] as usize, t[1] as usize, t[2] as usize];
        let [a, b, c] = ids.map(|v| point(&asset.positions, v));
        let [x, y, z] = ids.map(|v| point(posed, v));
        volume += dot(a, cross(b, c)) - dot(x, cross(y, z));
        let w = ids.map(|i| weights[i]);
        if w.iter().all(|v| *v <= 0.02) || w.iter().all(|v| *v >= 0.98) {
            continue;
        }
        let n = cross(sub(b, a), sub(c, a));
        let size = len(n);
        if size < 1e-16 {
            continue;
        }
        area += size;
        let expected = quat_rotate(quat_axis_angle(axis, angle * w.iter().sum::<f64>() / 3.), n);
        if dot(expected, cross(sub(y, x), sub(z, x))) < 0. {
            bad += size;
        }
        for (r, p) in [
            (sub(b, a), sub(y, x)),
            (sub(c, a), sub(z, x)),
            (sub(c, b), sub(z, y)),
        ] {
            strain += size * (len(p) / len(r) - 1.).powi(2);
        }
    }
    Score {
        volume: (volume / (6. * j.part)).abs(),
        fold: bad / area.max(1e-16),
        stretch: (strain / (3. * area.max(1e-16))).sqrt(),
    }
}

fn measure(asset: &Asset, js: &[Joint], clip: &Clip, selected: &[usize]) -> Scores {
    selected
        .par_iter()
        .map(|&k| {
            let j = &js[k];
            let weights: Vec<f64> = asset
                .skin_index
                .chunks_exact(4)
                .zip(asset.skin_weight.chunks_exact(4))
                .map(|(ids, w)| {
                    (0..4)
                        .filter(|&i| j.bones[ids[i] as usize])
                        .map(|i| w[i] as f64)
                        .sum()
                })
                .collect();
            let mut worst = Score::default();
            for i in 0..rom::POSES.len() {
                let (matrix, positions) = pose_at(asset, Some(clip), rom::pose_time(k, i));
                let (posed, _) = skin_vertices(asset, &matrix, &positions);
                let s = pose_score(asset, &posed, j, i, &weights);
                worst.volume = worst.volume.max(s.volume);
                worst.fold = worst.fold.max(s.fold);
                worst.stretch = worst.stretch.max(s.stretch);
            }
            (asset.bones[j.bone].name.clone(), worst)
        })
        .collect()
}

fn mirror(name: &str) -> Option<String> {
    name.strip_suffix("_L")
        .map(|u| format!("{u}_R"))
        .or_else(|| name.strip_suffix("_R").map(|u| format!("{u}_L")))
}

fn targets(
    asset: &Asset,
    js: &[Joint],
    requested: Option<Vec<String>>,
    clip: &Clip,
) -> Result<Vec<Vec<usize>>> {
    let name = |k: usize| asset.bones[js[k].bone].name.as_str();
    ensure!(!js.is_empty(), "this asset has no swept joints");
    let names = if let Some(v) = requested {
        v
    } else {
        let all = measure(asset, js, clip, &(0..js.len()).collect::<Vec<_>>());
        vec![all
            .iter()
            .max_by(|a, b| a.1.cost().total_cmp(&b.1.cost()))
            .unwrap()
            .0
            .clone()]
    };
    ensure!(!names.is_empty(), "select at least one joint");
    let mut groups: Vec<Vec<usize>> = vec![];
    for n in names {
        let k = (0..js.len())
            .find(|&k| name(k) == n)
            .with_context(|| format!("no swept joint {n}"))?;
        if groups.iter().flatten().any(|&a| a == k) {
            continue;
        }
        let mut group = vec![k];
        if let Some(other) = mirror(&n) {
            if let Some(m) = (0..js.len()).find(|&k| name(k) == other) {
                group.push(m);
            }
        }
        group.sort_unstable();
        groups.push(group);
    }
    Ok(groups)
}

fn cost(scores: &Scores, names: &[String]) -> f64 {
    names.iter().map(|n| scores[n].cost()).sum()
}

fn improves(candidate: &Scores, best: &Scores, before: &Scores, names: &[String]) -> bool {
    candidate.iter().all(|(n, s)| s.safe(before[n])) && cost(candidate, names) + 1e-6 < cost(best, names)
}

fn diffuse(recipe: &Recipe, names: &[String], strength: f64) -> Recipe {
    let mut trial = recipe.clone();
    let diff = &mut trial.0["skin"]["diffusion"];
    if diff.is_null() {
        *diff = json!({"iterations":8, "anchor":0.15,"strength":0.0});
    }
    if diff["regions"].is_null() {
        diff["regions"] = json!([]);
    }
    let regions = diff["regions"].as_array_mut().unwrap();
    for name in names {
        if let Some(r) = regions.iter_mut().find(|r| r["bone"] == *name) {
            r["strength"] = json!(strength);
        } else {
            regions.push(json!({"bone":name,"strength":strength}));
        }
    }
    trial
}

fn same_mesh(a: &Asset, b: &Asset) -> bool {
    a.positions == b.positions && a.indices == b.indices && a.bone_index == b.bone_index
}

fn comparison(
    a: &Asset,
    b: &Asset,
    js: &[Joint],
    clip: &Clip,
    targets: &[usize],
    out: &Path,
) -> Result<(Vec<String>, String)> {
    let opts = Options {
        width: 320,
        height: 320,
        ground: false,
        ..Default::default()
    };
    let mut strips = vec![];
    let mut summary = vec![];
    for &k in targets {
        let name = &a.bones[js[k].bone].name;
        let camera = joint_camera(a, name)?;
        let mut tiles = vec![];
        for (label, asset) in [("before", a), ("after", b)] {
            for (i, pose) in rom::POSES.iter().enumerate() {
                let scene = from_asset(asset, Some(clip), rom::pose_time(k, i), None)?;
                let tile = (format!("{label} {pose}"), render(&scene.meshes, &camera, &opts));
                if strips.is_empty() && i % 2 == 0 {
                    summary.push(tile.clone());
                }
                tiles.push(tile);
            }
        }
        let f = out.join(format!("joint-{k}.png"));
        contact_sheet(&tiles, 6, Some(name)).save(&f)?;
        strips.push(f.display().to_string());
    }
    let path = out.join("comparison.png");
    contact_sheet(&summary, 3, Some(&a.bones[js[targets[0]].bone].name)).save(&path)?;
    Ok((strips, path.display().to_string()))
}

/// Optimize the named joints and their mirrors, or the worst pair if unspecified.
pub fn optimize(recipe: &Recipe, out: &Path, joints: Option<Vec<String>>, rounds: usize) -> Result<Value> {
    ensure!((1..=4).contains(&rounds), "rig optimize expects 1..4 rounds");
    ensure!(
        !out.exists() || out.read_dir()?.next().is_none(),
        "use a fresh rig optimization directory"
    );
    for field in ["rig", "skin"] {
        ensure!(
            recipe.get(field).is_null() || recipe.get(field).is_object(),
            "{field} must be an object"
        );
    }
    let original = gb_rig::assemble(recipe, &Default::default())?;
    check_anatomy(recipe, &original).context("initial rig")?;
    let apps = diag::appendages(recipe, &original);
    let js = rom::joints(&original, recipe, &apps);
    let clip = rom::clip(&original, &js);
    let groups = targets(&original, &js, joints, &clip)?;
    let selected: Vec<_> = groups.iter().flatten().copied().collect();
    let named = |k: usize| original.bones[js[k].bone].name.clone();
    let names: Vec<_> = selected.iter().copied().map(named).collect();
    let guard: Vec<_> = (0..js.len())
        .filter(|&k| {
            selected.iter().any(|&s| {
                k == s
                    || js[s].parent == js[k].bone
                    || js[k].parent == js[s].bone
                    || js[s].parent == js[k].parent
            })
        })
        .collect();
    let before = measure(&original, &js, &clip, &guard);
    let mut best = before.clone();
    let mut winner = recipe.clone();
    let mut trials = vec![];
    for strength in [0.5, 1.0] {
        let trial = diffuse(recipe, &names, strength);
        let a = match gb_rig::assemble(&trial, &Default::default()) {
            Ok(a) => a,
            Err(e) => {
                trials.push(json!({"diffusion":strength,"rejected":e.to_string()}));
                continue;
            }
        };
        ensure!(same_mesh(&original, &a), "diffusion changed rest geometry");
        if let Err(e) = check_anatomy(&trial, &a) {
            trials.push(json!({"diffusion":strength,"rejected":format!("{e:#}")}));
            continue;
        }
        let s = measure(&a, &js, &clip, &guard);
        let accepted = improves(&s, &best, &before, &names);
        trials.push(json!({"diffusion":strength,"accepted":accepted,"score":cost(&s,&names)}));
        if accepted {
            winner = trial;
            best = s;
        }
    }
    let mut asset = gb_rig::assemble(&winner, &Default::default())?;
    for round in 0..rounds {
        for group in &groups {
            let k = group[0];
            let step = js[k].zone_radius.min(len(sub(
                asset.bones[js[k].bone].rest,
                asset.bones[js[k].parent].rest,
            ))) * 0.12
                / 2f64.powi(round as i32);
            if step < 1e-6 {
                continue;
            }
            let offsets = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
            let starts: Vec<_> = group.iter().map(|&i| asset.bones[js[i].bone].rest).collect();
            let group_names: Vec<_> = group.iter().copied().map(named).collect();
            let mut choice = starts.clone();
            for axis in offsets {
                for sign in [-1., 1.] {
                    let mut delta = scale(axis, step * sign);
                    for (&i, &start) in group.iter().zip(&starts) {
                        asset.bones[js[i].bone].rest = add(start, delta);
                        delta[0] = -delta[0];
                    }
                    if !recipe.get("anatomy").is_null() {
                        let mut trial = winner.clone();
                        for &i in group {
                            let p = asset.bones[js[i].bone].rest;
                            trial.0["rig"]["pivots"][named(i)] = json!(sub(p, [0., asset.ground, 0.]));
                        }
                        if let Err(e) = check_anatomy(&trial, &asset) {
                            trials.push(json!({"joint":named(k),"delta":scale(axis,step*sign),"rejected":format!("{e:#}")}));
                            continue;
                        }
                    }
                    let s = measure(&asset, &js, &clip, group);
                    let accepted = improves(&s, &best, &before, &group_names);
                    trials.push(json!({"joint":named(k),"delta":scale(axis,step*sign),"score":cost(&s,&group_names),"accepted":accepted}));
                    if accepted {
                        best.extend(s);
                        for (&i, dest) in group.iter().zip(&mut choice) {
                            *dest = asset.bones[js[i].bone].rest;
                        }
                    }
                }
            }
            for ((&i, &start), &p) in group.iter().zip(&starts).zip(&choice) {
                asset.bones[js[i].bone].rest = p;
                if p != start {
                    winner.0["rig"]["pivots"][named(i)] = json!(sub(p, [0., asset.ground, 0.]));
                }
            }
        }
    }
    let mut rebuilt = gb_rig::assemble(&winner, &Default::default())?;
    ensure!(same_mesh(&rebuilt, &original), "pivot edit changed rest geometry");
    let final_js = rom::joints(&rebuilt, &winner, &apps);
    let final_clip = rom::clip(&rebuilt, &final_js);
    let checks: Vec<_> = guard
        .iter()
        .filter_map(|&i| final_js.iter().position(|j| j.bone == js[i].bone))
        .collect();
    let mut after = measure(&rebuilt, &final_js, &final_clip, &checks);
    let fixed = measure(&rebuilt, &js, &clip, &guard);
    let changed = checks.len() == guard.len()
        && improves(&after, &before, &before, &names)
        && improves(&fixed, &before, &before, &names);
    if !changed {
        winner = recipe.clone();
        rebuilt = gb_rig::assemble(recipe, &Default::default())?;
        after = before.clone();
    }
    let anatomy = check_anatomy(&winner, &rebuilt).context("reassembled rig")?;
    fs::create_dir_all(out)?;
    let (strips, sheet) = comparison(&original, &rebuilt, &js, &clip, &selected, out)?;
    let path = out.join("candidate.json");
    let report = out.join("rig-optimization.json");
    let mut result = json!({"recipe":path,"report":report,"contactSheet":sheet,"strips":strips,"joints":names,"shapePreserved":true,"changed":changed,
        "before":before,"after":after,"beforeCost":cost(&before,&names),"afterCost":cost(&after,&names),
        "look":"Compare the six poses per joint in strips. Check the selected clips and full gates separately."});
    if !recipe.get("anatomy").is_null() {
        result["anatomy"] = anatomy;
    }
    writeln!(
        fs::File::create_new(&path)?,
        "{}",
        serde_json::to_string_pretty(&winner.0)?
    )?;
    result["trials"] = json!(trials);
    writeln!(
        fs::File::create_new(&report)?,
        "{}",
        serde_json::to_string_pretty(&result)?
    )?;
    result.as_object_mut().unwrap().remove("trials");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_other_joints_and_each_metric() {
        let score = Score {
            volume: 0.2,
            fold: 0.01,
            stretch: 0.1,
        };
        let before = Scores::from([("a".into(), score), ("b".into(), score)]);
        let mut trial = before.clone();
        trial.get_mut("a").unwrap().volume = 0.1;
        let targets = ["a".to_string()];
        assert!(improves(&trial, &before, &before, &targets));
        trial.get_mut("b").unwrap().fold = 0.02;
        assert!(!improves(&trial, &before, &before, &targets));
        trial.insert("b".into(), score);
        trial.get_mut("a").unwrap().stretch = 0.12;
        assert!(!improves(&trial, &before, &before, &targets));
    }

    #[test]
    fn mirrors_targets_and_preserves_dense_shape_without_clips() -> Result<()> {
        let mut recipe = crate::ops::new_recipe("test", "quadruped")?;
        recipe["clay"]["voxel"] = json!(0.025);
        recipe["motion"]["include"] = json!([]);
        let mut recipe = Recipe::from_value(recipe)?;
        let initial = gb_rig::assemble(&recipe, &Default::default())?;
        let width = (initial.bone("fore_upper_L").unwrap().rest[0]
            - initial.bone("fore_upper_R").unwrap().rest[0])
            .abs();
        recipe.0["anatomy"] = json!({"checks":[{"name":"width","metric":"distance","bones":["fore_upper_L","fore_upper_R"],
            "axis":"x","target":width,"tolerance":0.0001,"source":"test","confidence":"estimated"}]});
        let out = std::env::temp_dir().join(format!("gb-rig-optimize-{}", std::process::id()));
        let r = optimize(&recipe, &out, Some(vec!["fore_upper_L".into()]), 1)?;
        assert_eq!(r["joints"].as_array().unwrap().len(), 2);
        assert!(r["joints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "fore_upper_R"));
        assert_eq!(r["shapePreserved"], true);
        assert_eq!(r["anatomy"]["pass"], true);
        let report: Value = serde_json::from_slice(&fs::read(out.join("rig-optimization.json"))?)?;
        assert!(report["trials"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["delta"].is_array() && t["rejected"].as_str().unwrap_or("").contains("anatomy")));
        assert!(r["afterCost"].as_f64() <= r["beforeCost"].as_f64());
        let winner = Recipe::load(&out.join("candidate.json"))?;
        assert_eq!(winner.get("anatomy"), recipe.get("anatomy"));
        assert!(same_mesh(
            &gb_rig::assemble(&winner, &Default::default())?,
            &initial
        ));
        assert!(out.join("comparison.png").is_file());
        assert!(optimize(&recipe, &out, None, 1).is_err());
        fs::remove_dir_all(out)?;
        Ok(())
    }
}
