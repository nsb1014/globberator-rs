//! Primitive ownership anchors a Jacobi diffusion over mesh edges. Each
//! shell has a separate field and isolated pieces share no neighbours.
use crate::skin::{write_influences, Skin};
use anyhow::{ensure, Context, Result};
use gb_clay::{Owner, Prim};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Settings {
    iterations: Option<usize>,
    strength: Option<f64>,
    anchor: Option<f64>,
    #[serde(default)]
    regions: Vec<Region>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Region {
    bone: String,
    strength: Option<f64>,
    anchor: Option<f64>,
}

#[derive(Clone, Copy)]
struct Control {
    strength: f64,
    anchor: f64,
}

impl Control {
    fn new(strength: f64, anchor: f64) -> Result<Self> {
        ensure!(
            (0.0..=1.0).contains(&anchor) && (0.0..=1.0).contains(&strength),
            "skin.diffusion strength and anchor must be in 0..1"
        );
        Ok(Self { strength, anchor })
    }
}

pub(crate) struct Diffusion {
    iterations: usize,
    by_bone: Vec<Control>,
}

#[derive(Clone, Copy, Default)]
struct Weights {
    bone: [u16; 4],
    weight: [f32; 4],
}

impl Weights {
    fn contribute(&self, acc: &mut Vec<(u16, f64)>, share: f64) {
        if share == 0.0 {
            return;
        }
        for (b, w) in self.bone.into_iter().zip(self.weight) {
            if w <= 0.0 {
                continue;
            }
            let amount = f64::from(w) * share;
            if let Some(e) = acc.iter_mut().find(|e| e.0 == b) {
                e.1 += amount;
            } else {
                acc.push((b, amount));
            }
        }
    }

    fn top(acc: &mut [(u16, f64)]) -> Self {
        // Keep the work buffers at four lanes, just like the exported skin.
        acc.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let sum: f64 = acc.iter().take(4).map(|x| x.1).sum();
        let mut result = Self::default();
        for (k, &(b, w)) in acc.iter().take(4).enumerate() {
            result.bone[k] = b;
            result.weight[k] = (w / sum) as f32;
        }
        result
    }
}

impl Diffusion {
    pub fn parse(spec: &Value, index: &HashMap<String, usize>) -> Result<Self> {
        let s: Settings = serde_json::from_value(spec.clone()).context("skin.diffusion")?;
        let iterations = s.iterations.unwrap_or(8);
        ensure!(
            (1..=256).contains(&iterations),
            "skin.diffusion.iterations must be in 1..256"
        );
        let default = Control::new(s.strength.unwrap_or(1.0), s.anchor.unwrap_or(0.15))?;
        let mut by_bone = vec![default; index.len()];
        let mut seen = HashSet::new();
        for r in s.regions {
            let &i = index
                .get(&r.bone)
                .with_context(|| format!("skin.diffusion.regions: no bone {}", r.bone))?;
            ensure!(
                seen.insert(i),
                "skin.diffusion.regions: duplicate bone {}",
                r.bone
            );
            by_bone[i] = Control::new(
                r.strength.unwrap_or(default.strength),
                r.anchor.unwrap_or(default.anchor),
            )?;
        }
        Ok(Self {
            iterations,
            by_bone,
        })
    }

    pub fn apply(
        &self,
        positions: &[f32],
        triangles: &[u32],
        prims: &[Prim],
        index: &HashMap<String, usize>,
        skin: &mut Skin,
    ) -> Result<()> {
        let n = positions.len() / 3;
        // A subtractive shape cuts a surface but cannot own its skin. Test
        // all additive candidates, even across gaps wider than weightFalloff.
        let seeds: Vec<Weights> = positions
            .par_chunks_exact(3)
            .map(|v| -> Result<_> {
                let p = [v[0] as f64, v[1] as f64, v[2] as f64];
                let mut best = f64::INFINITY;
                let mut owner = None;
                for q in prims {
                    if q.subtract || matches!(q.owner, Owner::None) {
                        continue;
                    }
                    let d = q.sdf(p);
                    if d < best {
                        best = d;
                        owner = Some(&q.owner);
                    }
                }
                let mut seed = Weights::default();
                match owner {
                    Some(Owner::Bone(name)) => {
                        seed.bone[0] = *index
                            .get(name)
                            .with_context(|| format!("skin.diffusion: no bone {name}"))?
                            as u16;
                        seed.weight[0] = 1.;
                    }
                    Some(Owner::Weights(f)) => {
                        write_influences(&f(p), index, &mut seed.bone, &mut seed.weight)?
                    }
                    _ => anyhow::bail!("skin.diffusion: no additive primitive owns {p:?}"),
                }
                ensure!(seed.weight[0] > 0., "skin.diffusion: empty seed at {p:?}");
                Ok(seed)
            })
            .collect::<Result<_>>()?;

        let neighbours = crate::skin::neighbours(n, triangles);
        let mut current = seeds.clone();
        let mut next = vec![Weights::default(); n];
        for _ in 0..self.iterations {
            next.par_iter_mut()
                .enumerate()
                .for_each_init(Vec::new, |acc, (v, out)| {
                    let seed = seeds[v];
                    let anchor = self.by_bone[seed.bone[0] as usize].anchor;
                    let near = &neighbours[v];
                    if near.is_empty() || anchor == 1.0 {
                        *out = seed;
                        return;
                    }
                    acc.clear();
                    seed.contribute(acc, anchor);
                    let share = (1.0 - anchor) / (near.len() + 1) as f64;
                    current[v].contribute(acc, share);
                    for &u in near {
                        current[u].contribute(acc, share);
                    }
                    *out = Weights::top(acc);
                });
            std::mem::swap(&mut current, &mut next);
        }
        // Blend only at the end. Mixing proximity weights into every pass
        // would propagate unwanted influences across disconnected surfaces.
        let mut acc = Vec::new();
        for (v, seed) in seeds.iter().enumerate() {
            let strength = self.by_bone[seed.bone[0] as usize].strength;
            if strength == 0. {
                continue;
            }
            let ids = &mut skin.index[4 * v..4 * v + 4];
            let weights = &mut skin.weight[4 * v..4 * v + 4];
            let mut out = current[v];
            if strength < 1. {
                let original = Weights {
                    bone: ids[..].try_into().unwrap(),
                    weight: weights[..].try_into().unwrap(),
                };
                acc.clear();
                original.contribute(&mut acc, 1. - strength);
                out.contribute(&mut acc, strength);
                out = Weights::top(&mut acc);
            }
            ids.copy_from_slice(&out.bone);
            weights.copy_from_slice(&out.weight);
        }
        Ok(())
    }
}
