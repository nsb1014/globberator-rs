//! Additive tracks on the exported hierarchy. This layer sits after procedural
//! posing (including IK) and before spring simulation, for every locomotion mode.
use super::m3::{euler, smooth};
use anyhow::{ensure, Context, Result};
use gb_core::math::{add, lerp3, quat_mul, Quat, V3};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
enum Channel {
    Rotation,
    Translation,
}

pub(super) struct BoneTrack {
    bones: Vec<usize>,
    channel: Channel,
    keys: Vec<[f64; 4]>,
    delay: f64,
    pub(super) phase: bool,
}

impl BoneTrack {
    pub(super) fn parse(
        name: &str,
        value: &Value,
        names: &[String],
        parents: &[Option<usize>],
        phase: bool,
    ) -> Result<Self> {
        let (bone, channel) = name
            .rsplit_once('.')
            .context("expected bone:NAME.rotation or bone:NAME.translation")?;
        let channel = match channel {
            "rotation" => Channel::Rotation,
            "translation" => Channel::Translation,
            _ => anyhow::bail!("unknown bone channel {channel:?}; use rotation or translation"),
        };
        let index = |n: &str| -> Result<usize> {
            let i = names
                .iter()
                .position(|s| s == n)
                .with_context(|| format!("unknown bone {n:?}"))?;
            ensure!(i != 0, "the scene root is reserved for root motion");
            Ok(i)
        };
        let mut bones = vec![index(bone)?];
        let mut delay = 0.;
        let rows = if let Some(obj) = value.as_object() {
            for field in obj.keys() {
                ensure!(
                    matches!(field.as_str(), "keys" | "chain" | "delay"),
                    "unknown bone track option {field:?}"
                );
            }
            if let Some(chain) = obj.get("chain") {
                for child in chain
                    .as_array()
                    .context("chain must be an array of child bone names")?
                {
                    let child = child.as_str().context("expected a child bone name")?;
                    let b = index(child)?;
                    ensure!(
                        parents[b] == bones.last().copied(),
                        "{child:?} must be a direct child of the preceding bone"
                    );
                    bones.push(b);
                }
            }
            if let Some(v) = obj.get("delay") {
                delay = v.as_f64().context("delay must be a number")?;
                ensure!(
                    bones.len() > 1 && delay >= 0.,
                    "delay requires a chain and must be nonnegative"
                );
            }
            obj.get("keys").context("missing keys")?
        } else {
            value
        };
        let keys: Vec<[f64; 4]> =
            serde_json::from_value(rows.clone()).context("expected [[t, x, y, z], ...]")?;
        ensure!(
            !keys.is_empty() && keys[0][0] >= 0. && keys.windows(2).all(|w| w[0][0] < w[1][0]),
            "expected nonempty keys in strictly increasing time order starting at or after zero"
        );
        ensure!(
            !phase || keys.last().unwrap()[0] <= 1.,
            "overlay phase must be in 0..1"
        );
        ensure!(
            keys.iter().flatten().all(|v| (*v as f32).is_finite()) && (delay as f32).is_finite(),
            "bone track values and delay must fit glTF numbers"
        );
        Ok(Self {
            bones,
            channel,
            keys,
            delay,
            phase,
        })
    }

    pub(super) fn end_time(&self) -> f64 {
        self.keys.last().unwrap()[0] + self.delay * (self.bones.len() - 1) as f64
    }

    fn sample(&self, t: f64) -> V3 {
        let xyz = |[_, x, y, z]: [f64; 4]| [x, y, z];
        let i = self.keys.partition_point(|key| key[0] < t);
        if i == 0 {
            return xyz(self.keys[0]);
        }
        let a = self.keys[i - 1];
        let Some(&b) = self.keys.get(i) else {
            return xyz(a);
        };
        lerp3(xyz(a), xyz(b), smooth((t - a[0]) / (b[0] - a[0])))
    }

    pub(super) fn apply(
        &self,
        duration: f64,
        looped: bool,
        q: &mut [Vec<Quat>],
        t: &mut [Vec<V3>],
    ) {
        let period = if self.phase { 1. } else { duration };
        let frames = q.len() - 1;
        for (i, (rot, pos)) in q.iter_mut().zip(t).enumerate() {
            let time = period * i as f64 / frames as f64;
            for (k, &b) in self.bones.iter().enumerate() {
                let at = time - k as f64 * self.delay;
                let value = self.sample(if looped { at.rem_euclid(period) } else { at });
                match self.channel {
                    Channel::Rotation => {
                        let [x, y, z] = value.map(f64::to_radians);
                        rot[b] = quat_mul(rot[b], euler(x, y, z).to_quat());
                    }
                    Channel::Translation => pos[b] = add(pos[b], value),
                }
            }
        }
    }

    pub(super) fn translates(&self, bone: usize) -> bool {
        self.channel == Channel::Translation && self.bones.contains(&bone)
    }

    pub(super) fn rotates(&self, bone: usize) -> bool {
        self.channel == Channel::Rotation && self.bones.contains(&bone)
    }
}
