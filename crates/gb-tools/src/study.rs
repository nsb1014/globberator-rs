//! Project an animated skeleton into the same coordinate system as sparse
//! observations. The preview and fitting path use exactly the same samples.
use anyhow::{ensure, Context, Result};
use gb_core::Recipe;
use gb_rig::Asset;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

type Point = [f64; 2];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Study {
    clip: String,
    view: View,
    origin: String,
    scale: [String; 2],
    segments: Vec<Segment>,
    #[serde(default)]
    references: Vec<Observation>,
    #[serde(default)]
    research: Value,
}

#[derive(Deserialize, serde::Serialize, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum View {
    Side,
    Front,
    Top,
}
impl View {
    fn project(self, [x, y, z]: [f64; 3]) -> Point {
        match self {
            Self::Side => [-z, y],
            Self::Front => [x, y],
            Self::Top => [x, z],
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    name: String,
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    source: String,
    phase: f64,
    origin: Option<Point>,
    scale: Option<f64>,
    points: BTreeMap<String, Point>,
    note: Option<String>,
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn normalize([x, y]: Point, [ox, oy]: Point, span: f64) -> Result<Point> {
    let p = [(x - ox) / span, (y - oy) / span];
    ensure!(p.iter().all(|v| v.is_finite()), "invalid normalized point");
    Ok(p)
}

impl Observation {
    fn align(&mut self) -> Result<()> {
        ensure!(
            (0.0..=1.).contains(&self.phase),
            "reference phase must be in [0,1]"
        );
        ensure!(
            !self.source.trim().is_empty() && !self.points.is_empty(),
            "each reference needs a source and points"
        );
        match (self.origin, self.scale) {
            (None, None) => (),
            (Some(origin), Some(span)) if span > 0. => {
                for p in self.points.values_mut() {
                    *p = normalize(*p, origin, span)?;
                    p[1] = -p[1]; // image rows increase downward
                }
            }
            _ => anyhow::bail!("pixel references require both origin and positive scale"),
        }
        Ok(())
    }
}

fn angle(a: Point, b: Point) -> Option<f64> {
    (distance(a, b) > 1e-9).then(|| (b[0] - a[0]).atan2(a[1] - b[1]).to_degrees())
}

fn measure(recipe: &Recipe, asset: &Asset, spec: &Value, preview: bool) -> Result<Value> {
    let mut study: Study = serde_json::from_value(spec.clone()).context("invalid motion study")?;
    let index = |name: &str| {
        asset
            .bone_index
            .get(name)
            .copied()
            .with_context(|| format!("unknown study bone {name}"))
    };
    let project = |p| study.view.project(p);
    let origin = index(&study.origin)?;
    let [a, b] = &study.scale;
    let rest = |name: &str| -> Result<Point> { Ok(project(asset.bones[index(name)?].rest)) };
    let span = distance(rest(a)?, rest(b)?);
    ensure!(span > 1e-9, "study scale collapses in this view");
    ensure!(
        !study.segments.is_empty(),
        "study needs at least one segment"
    );
    let mut segments = vec![];
    let mut pairs = vec![];
    for s in &study.segments {
        let (from, to) = (index(&s.from)?, index(&s.to)?);
        ensure!(
            from != to && !s.name.trim().is_empty(),
            "segment needs a name and two different bones"
        );
        segments.push(json!({"name":s.name,"from":from,"to":to}));
        pairs.push((from, to));
    }
    let mut phases = vec![];
    for r in &mut study.references {
        r.align()?;
        for name in r.points.keys() {
            index(name)?;
        }
        phases.push(r.phase);
    }
    let clip = gb_motion::build_clips(asset, recipe, Some(std::slice::from_ref(&study.clip)))?
        .pop()
        .context("missing study clip")?;
    ensure!(
        clip.duration.is_finite() && clip.duration > 0.,
        "invalid clip duration"
    );
    if preview {
        phases.extend(
            clip.times
                .iter()
                .map(|&t| (t as f64 / clip.duration).clamp(0., 1.)),
        );
    }
    phases.sort_by(f64::total_cmp);
    phases.dedup();
    let mut frames = vec![];
    let mut references = vec![];
    let (mut sum, mut count) = (0., 0usize);
    for phase in phases {
        let seconds = phase * clip.duration;
        let (_, pose) = gb_motion::pose_at(asset, Some(&clip), seconds);
        let anchor = project(pose[origin]);
        let points = pose
            .iter()
            .map(|&p| normalize(project(p), anchor, span))
            .collect::<Result<Vec<_>>>()?;
        for r in study.references.iter().filter(|r| r.phase == phase) {
            let mut errors = BTreeMap::new();
            for (name, &target) in &r.points {
                // The moving origin is fixed at zero by construction. Retain it
                // for drawing the reference, but never reward it in a fit.
                if *name == study.origin {
                    continue;
                }
                let actual = points[index(name)?];
                let error = distance(actual, target);
                sum += error;
                count += 1;
                errors.insert(name,json!({"actual":actual,"distance":error,"delta":[actual[0]-target[0],actual[1]-target[1]]}));
            }
            references.push(json!({"phase":phase,"source":r.source,"note":r.note,"points":r.points,"errors":errors}));
        }
        if preview {
            let angles: Vec<_> = pairs
                .iter()
                .map(|&(i, j)| angle(points[i], points[j]))
                .collect();
            frames.push(json!({"phase":phase,"seconds":seconds,"points":points,"angles":angles}));
        }
    }
    ensure!(sum.is_finite(), "nonfinite study distance");
    let mean = (count > 0).then(|| sum / count as f64);
    if !preview {
        return Ok(json!(mean));
    }
    let bones: Vec<_> = asset
        .bones
        .iter()
        .map(|b| json!({"name":b.name,"parent":b.parent}))
        .collect();
    Ok(
        json!({"clip":study.clip,"duration":clip.duration,"view":study.view,"origin":study.origin,
        "scale":study.scale,"restSpan":span,"bones":bones,"segments":segments,"frames":frames,
        "research":study.research,"references":references,"meanDistance":mean,"observations":count,
        "angleConvention":"Degrees from screen down, positive toward screen right. Null when projected endpoints coincide."}),
    )
}

pub(crate) fn cost(recipe: &Recipe, asset: &Asset, spec: &Value) -> Result<f64> {
    measure(recipe, asset, spec, false)?
        .as_f64()
        .context("study objective needs a reference point other than the moving origin")
}

pub fn run(recipe: &Recipe, spec: &Value, out: &Path, draft: bool) -> Result<Value> {
    let asset = if draft {
        gb_rig::asset::draft(recipe)?
    } else {
        gb_rig::assemble(recipe, &Default::default())?
    };
    let mut data = measure(recipe, &asset, spec, true)?;
    data["draft"] = json!(draft);
    if draft {
        data["draftReport"] = asset.report;
    }
    fs::create_dir_all(out)?;
    let report = out.join("motion-study.json");
    let sheet = out.join("motion-study.svg");
    fs::write(&sheet, crate::study_plot::svg(&data))?;
    fs::write(&report, serde_json::to_vec_pretty(&data)?)?;
    Ok(
        json!({"sheet":sheet,"report":report,"clip":data["clip"],"draft":draft,
        "draftReport":data.get("draftReport"),"meanDistance":data["meanDistance"],"observations":data["observations"],
        "review":"Compare the same phases in the mesh. Projected distances are advisory and depend on camera, scale and landmark placement."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example(name: &str) -> Result<(Recipe, Value)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name);
        Ok((
            Recipe::load(&dir.join("recipe.json"))?,
            serde_json::from_slice(&fs::read(dir.join("study.json"))?)?,
        ))
    }

    #[test]
    fn three_body_plans_preview_without_skinning() -> Result<()> {
        for name in ["beagle", "moth", "ray"] {
            let (recipe, spec) = example(name)?;
            let asset = gb_rig::asset::draft(&recipe)?;
            let data = measure(&recipe, &asset, &spec, true)?;
            assert!(data["frames"].as_array().unwrap().len() > 2);
            assert_eq!(
                data["frames"][0]["points"].as_array().unwrap().len(),
                asset.bones.len()
            );
            assert_eq!(
                data["frames"][0]["angles"].as_array().unwrap().len(),
                spec["segments"].as_array().unwrap().len()
            );
            assert!(crate::study_plot::svg(&data).contains("Endpoint paths"));
        }
        Ok(())
    }

    #[test]
    fn aligned_off_key_pixels_and_known_displacement() -> Result<()> {
        let (recipe, mut spec) = example("beagle")?;
        let asset = gb_rig::asset::draft(&recipe)?;
        let observation = json!({"phase":0.314159,"points":{"chest":[0,0]},"source":"synthetic"});
        spec["references"] = json!([observation]);
        let actual = measure(&recipe, &asset, &spec, true)?;
        let [x, y]: Point =
            serde_json::from_value(actual["references"][0]["errors"]["chest"]["actual"].clone())?;
        let r = &mut spec["references"][0];
        r["origin"] = json!([400, 300]);
        r["scale"] = json!(100);
        r["points"]["chest"] = json!([400. + 100. * x, 300. - 100. * y]);
        assert!(cost(&recipe, &asset, &spec)? < 1e-9);
        spec["references"][0]["points"]["chest"] = json!([403. + 100. * x, 304. - 100. * y]);
        let target = cost(&recipe, &asset, &spec)?;
        assert!((target - 0.05).abs() < 1e-9);
        assert_eq!(
            measure(&recipe, &asset, &spec, true)?["meanDistance"],
            json!(target)
        );
        spec["references"][0]["points"]["pelvis"] = json!([400, 300]);
        assert_eq!(cost(&recipe, &asset, &spec)?, target);
        spec["references"][0]["points"] = json!({"pelvis":[400,300]});
        let anchor_only = measure(&recipe, &asset, &spec, true)?;
        assert_eq!(anchor_only["observations"], 0);
        assert!(anchor_only["meanDistance"].is_null());
        assert!(cost(&recipe, &asset, &spec).is_err());
        spec["references"][0]["phase"] = json!(1.1);
        assert!(cost(&recipe, &asset, &spec).is_err());
        spec["references"] = json!([]);
        assert!(cost(&recipe, &asset, &spec).is_err());
        spec["scale"] = json!(["chest", "chest"]);
        assert!(measure(&recipe, &asset, &spec, true).is_err());
        Ok(())
    }

    #[test]
    fn projected_angles_keep_direction_and_allow_occlusion() {
        let p = [0., 0.];
        assert_eq!(angle(p, p), None);
        assert_eq!(angle(p, [0., -1.]), Some(0.));
        assert_eq!(angle(p, [1., 0.]), Some(90.));
        assert_eq!(angle(p, [-1., 0.]), Some(-90.));
    }
}
