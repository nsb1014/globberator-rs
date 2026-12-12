//! Evaluate pinned references against unscaled rest geometry and the actual rig.
use anyhow::{ensure, Context, Result};
use gb_core::{
    math::{len, sub},
    Recipe,
};
use gb_rig::Asset;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    checks: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    name: String,
    source: String,
    confidence: String,
    target: f64,
    tolerance: f64,
    #[serde(default = "yes")]
    required: bool,
    #[serde(flatten)]
    metric: Metric,
}
fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(tag = "metric", rename_all = "snake_case", deny_unknown_fields)]
enum Metric {
    Aspect {
        axes: String,
    },
    Distance {
        bones: [String; 2],
        axis: Option<char>,
    },
    Offset {
        bones: [String; 2],
        axis: char,
    },
    LandmarkRatio {
        bones: [String; 2],
        axis: char,
        baseline: String,
        reference: Option<[String; 2]>,
    },
    Ratio {
        key: String,
    },
    LimbCount {
        role: String,
    },
    PairedPart {
        tag: String,
    },
    Silhouette {
        view: String,
        profile: Vec<f64>,
    },
    Coverage {
        axes: String,
        points: Vec<[f64; 2]>,
    },
    WidthRatio {
        side: String,
        band: [f64; 2],
        reference: [f64; 2],
        height: [f64; 2],
    },
}

fn axis(c: char) -> Result<usize> {
    "xyz".find(c).context("axis must be x, y or z")
}

struct Measurements<'a> {
    asset: &'a Asset,
    ratios: Option<Value>,
    profiles: HashMap<String, Vec<f64>>,
}

impl Measurements<'_> {
    fn value(&mut self, m: &Metric) -> Result<f64> {
        let a = self.asset;
        let joint = |name: &str| {
            a.bone(name)
                .map(|b| b.rest)
                .with_context(|| format!("missing landmark {name}"))
        };
        Ok(match m {
            Metric::Aspect { axes } => {
                ensure!(axes.chars().count() == 2, "expected two axes");
                let (lo, hi) = a.bounds();
                let span = sub(hi, lo);
                let mut chars = axes.chars();
                let i = axis(chars.next().unwrap())?;
                let j = axis(chars.next().unwrap())?;
                ensure!(
                    i != j && span[j] > 0.,
                    "invalid aspect axes or empty extent"
                );
                span[i] / span[j]
            }
            Metric::Distance { bones, axis: along } => {
                let d = sub(joint(&bones[1])?, joint(&bones[0])?);
                match along {
                    Some(c) => d[axis(*c)?].abs(),
                    None => len(d),
                }
            }
            Metric::Offset { bones, axis: c } => {
                sub(joint(&bones[1])?, joint(&bones[0])?)[axis(*c)?]
            }
            Metric::LandmarkRatio {
                bones,
                axis: c,
                baseline,
                reference,
            } => {
                let i = axis(*c)?;
                let span = |pair: &[String; 2]| -> Result<f64> {
                    Ok((joint(&pair[1])?[i] - joint(&pair[0])?[i]).abs())
                };
                let denom = match (baseline.as_str(), reference) {
                    ("joints", Some(pair)) => span(pair)?,
                    ("spine", None) => {
                        let stations = &a.layout.spine.stations;
                        (stations.last().context("missing spine")?.z - stations[0].z).abs()
                    }
                    ("withers", None) => self
                        .ratios
                        .get_or_insert_with(|| crate::diag::proportions(a))["ratios"]
                        ["withers_height"]["span"]
                        .as_f64()
                        .context("missing withers")?,
                    _ => anyhow::bail!(
                        "use baseline spine, withers or joints with a reference bone pair"
                    ),
                };
                ensure!(denom > 1e-9, "zero landmark baseline");
                span(bones)? / denom
            }
            Metric::Ratio { key } => self
                .ratios
                .get_or_insert_with(|| crate::diag::proportions(a))["ratios"][key]["ratio"]
                .as_f64()
                .with_context(|| format!("unknown proportion {key}"))?,
            Metric::LimbCount { role } => a
                .layout
                .limbs
                .iter()
                .filter(|(_, l)| l.role == *role)
                .count() as f64,
            Metric::PairedPart { tag } => {
                let mut sides = [false; 2];
                for p in &a.layout.primitives {
                    if !p.subtract && p.tag == *tag {
                        let x = p.bounds.min[0] + p.bounds.max[0];
                        if x.abs() > 1e-8 {
                            sides[usize::from(x > 0.)] = true;
                        }
                    }
                }
                sides.into_iter().filter(|b| *b).count() as f64
            }
            Metric::Coverage { axes, points } => {
                ensure!(
                    axes.chars().count() == 2 && (1..=128).contains(&points.len()),
                    "coverage needs two axes and 1–128 points"
                );
                let mut it = axes.chars();
                let i = axis(it.next().unwrap())?;
                let j = axis(it.next().unwrap())?;
                ensure!(i != j, "coverage needs distinct axes");
                let project = |index: u32| {
                    let k = index as usize * 3;
                    [a.positions[k + i] as f64, a.positions[k + j] as f64]
                };
                let cross = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
                    (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
                };
                let covered = points
                    .iter()
                    .filter(|&&p| {
                        a.indices.chunks_exact(3).any(|tri| {
                            let (u, v, w) = (project(tri[0]), project(tri[1]), project(tri[2]));
                            if cross(u, v, w) == 0. {
                                return false;
                            }
                            let edges = [cross(u, v, p), cross(v, w, p), cross(w, u, p)];
                            edges.iter().all(|&d| d >= 0.) || edges.iter().all(|&d| d <= 0.)
                        })
                    })
                    .count();
                covered as f64 / points.len() as f64
            }
            Metric::WidthRatio {
                side,
                band,
                reference,
                height,
            } => {
                ensure!(side == "L" || side == "R", "side must be L or R");
                let extent = |z: &[f64; 2]| -> Result<f64> {
                    let mut x = 0.0_f64;
                    for p in a.positions.chunks_exact(3) {
                        if (height[0]..height[1]).contains(&(p[1] as f64))
                            && (z[0]..z[1]).contains(&(p[2] as f64))
                        {
                            x = x.max(p[0] as f64 * if side == "L" { 1. } else { -1. });
                        }
                    }
                    ensure!(x > 0., "empty width measurement band");
                    Ok(x)
                };
                extent(band)? / extent(reference)?
            }
            Metric::Silhouette { view, profile } => {
                ensure!(
                    profile.len() == 64
                        && profile
                            .chunks_exact(2)
                            .all(|v| v == [-1., -1.] || (v[0] >= 0. && v[1] >= v[0]))
                        && profile.iter().any(|v| *v >= 0.),
                    "expected 32 nonnegative top/bottom pairs or [-1,-1] gaps"
                );
                if !self.profiles.contains_key(view) {
                    self.profiles
                        .insert(view.clone(), crate::silhouette::profile(a, view)?);
                }
                profile
                    .iter()
                    .zip(&self.profiles[view])
                    .map(|(&x, &y)| {
                        if (x < 0.) != (y < 0.) {
                            1.
                        } else {
                            (x - y).abs()
                        }
                    })
                    .sum::<f64>()
                    / 64.
            }
        })
    }
}

pub fn validate(recipe: &Recipe, asset: &Asset) -> Result<Value> {
    let Some(raw) = recipe.0.get("anatomy") else {
        return Ok(json!({"pass":true,"cost":0.0,"checks":[]}));
    };
    let spec: Spec = serde_json::from_value(raw.clone()).context("invalid anatomy")?;
    ensure!(!spec.checks.is_empty(), "anatomy needs checks");
    let mut data = Measurements {
        asset,
        ratios: None,
        profiles: HashMap::new(),
    };
    let mut names = HashSet::new();
    let mut rows = Vec::new();
    let mut pass = true;
    let mut cost = 0.;
    for c in spec.checks {
        ensure!(
            !c.name.trim().is_empty() && names.insert(c.name.clone()),
            "empty or duplicate anatomy check {}",
            c.name
        );
        ensure!(
            !c.source.trim().is_empty()
                && matches!(c.confidence.as_str(), "measured" | "estimated" | "design"),
            "{} needs a source and measured, estimated or design confidence",
            c.name
        );
        ensure!(c.tolerance > 0., "{} needs positive tolerance", c.name);
        let actual = data
            .value(&c.metric)
            .with_context(|| format!("anatomy check {}", c.name))?;
        let error = (actual - c.target).abs() / c.tolerance;
        cost += error;
        ensure!(cost.is_finite(), "invalid measurement in {}", c.name);
        pass &= !c.required || error <= 1.;
        rows.push(json!({"name":c.name,"source":c.source,"confidence":c.confidence,"target":c.target,"tolerance":c.tolerance,"required":c.required,"actual":actual,"pass":error<=1.}));
    }
    Ok(json!({"pass":pass,"cost":cost,"checks":rows}))
}

pub fn inspect(recipe: &Recipe, views: Vec<String>) -> Result<Value> {
    let a = gb_rig::assemble(recipe, &Default::default())?;
    let mut report = validate(recipe, &a)?;
    report["proportions"] = crate::diag::proportions(&a);
    report["configured"] = json!(recipe.0.get("anatomy").is_some());
    for view in views {
        report["profiles"][&view] = json!(crate::silhouette::profile(&a, &view)?);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn landmark_limits_are_pinned_and_advisory_errors_are_visible() -> Result<()> {
        let mut recipe = Recipe::from_value(crate::ops::new_recipe("anatomy", "quadruped")?)?;
        recipe.0["clay"]["voxel"] = json!(0.025);
        let a = gb_rig::assemble(&recipe, &Default::default())?;
        let mut check = json!({"metric":"distance","name":"shoulder spacing","bones":["fore_upper_L","fore_upper_R"],"target":10.0,"tolerance":0.1,"confidence":"design","source":"fixture"});
        let mut evaluate = |check: &Value| {
            recipe.0["anatomy"] = json!({"checks":[check]});
            validate(&recipe, &a)
        };
        assert_eq!(evaluate(&check)?["pass"], false);
        check["required"] = json!(false);
        let v = evaluate(&check)?;
        assert_eq!(v["pass"], true);
        assert_eq!(v["checks"][0]["pass"], false);
        check["bones"][1] = json!("absent");
        assert!(evaluate(&check).is_err());
        check["tolerance"] = json!(0);
        check["bones"][1] = json!("fore_upper_R");
        assert!(evaluate(&check).is_err());
        check["tolerance"] = json!(1);
        check["reqired"] = json!(true);
        assert!(evaluate(&check).is_err());
        Ok(())
    }
}
