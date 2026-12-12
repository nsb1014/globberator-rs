//! Oscillatory lift-based swimming. The fin bends about the animal's
//! longitudinal axis. The much smaller feather angle sets the local incidence.
use super::m3::{euler, rot, BACKV, M3, RIGHTV};
use super::rig::AnimRig;
use anyhow::{ensure, Result};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FinWave {
    pub limb: String,
    bend: Vec<f64>,
    feather: Vec<f64>,
    harmonic: Vec<f64>,
    lag: f64,
    harmonic_lag: f64,
    pitch: f64,
    heave: f64,
    #[serde(default)]
    tail: Option<String>,
    #[serde(default)]
    tail_pitch: Vec<f64>,
    #[serde(default)]
    tail_yaw: Vec<f64>,
}

impl FinWave {
    pub fn validate(&self, rig: &AnimRig, base: &str) -> Result<()> {
        ensure!(
            base == "swim" && rig.locomotion.as_deref() == Some("paddling"),
            "finWave requires a swim base and paddling locomotion"
        );
        let n = self.bend.len();
        let fins: Vec<_> = rig.limbs.iter().filter(|l| l.uid == self.limb).collect();
        ensure!(
            n > 0
                && fins.len() == 2
                && fins[0].side * fins[1].side < 0.
                && fins
                    .iter()
                    .all(|l| l.role == "fin" && l.bones.len() == n + 1)
                && self.feather.len() == n
                && self.harmonic.len() == n,
            "finWave needs a paired fin and one bend, feather and harmonic angle per segment"
        );
        let m = self.tail_pitch.len();
        if let Some(uid) = &self.tail {
            ensure!(
                m > 0
                    && m == self.tail_yaw.len()
                    && rig
                        .limbs
                        .iter()
                        .any(|l| l.uid == *uid && l.role == "tail" && l.bones.len() == m + 1),
                "finWave needs a matching tail and one pitch and yaw per tail segment"
            );
        } else {
            ensure!(
                m == 0 && self.tail_yaw.is_empty(),
                "finWave tail angles need a tail uid"
            );
        }
        ensure!(
            self.heave >= 0.
                && (self.heave as f32).is_finite()
                && self
                    .bend
                    .iter()
                    .chain(&self.feather)
                    .chain(&self.harmonic)
                    .chain(&self.tail_pitch)
                    .chain(&self.tail_yaw)
                    .chain([&self.pitch, &self.lag, &self.harmonic_lag])
                    .all(|x| x.abs() <= 180.),
            "invalid finWave amplitude or lag"
        );
        Ok(())
    }

    pub fn body(&self, phase: f64) -> (M3, f64) {
        (
            rot(RIGHTV, self.pitch.to_radians() * (phase + 0.2).cos()),
            -self.heave * phase.cos(),
        )
    }

    pub fn chain(&self, uid: &str, phase: f64, side: f64) -> Option<Vec<Option<M3>>> {
        let mut result = Vec::new();
        if uid == self.limb {
            for (i, &angle) in self.bend.iter().enumerate() {
                let a = phase - self.lag.to_radians() * i as f64;
                let b = 2. * phase - self.harmonic_lag.to_radians() * i as f64;
                let flex = angle * a.sin() + self.harmonic[i] * b.sin();
                let twist = self.feather[i] * a.cos();
                result.push(Some(
                    rot(BACKV, side * flex.to_radians()).mul(&rot(RIGHTV, twist.to_radians())),
                ));
            }
        } else if self.tail.as_deref() == Some(uid) {
            for (i, (&pitch, &yaw)) in self.tail_pitch.iter().zip(&self.tail_yaw).enumerate() {
                let p = pitch.to_radians() * (phase - 0.40 * (i + 1) as f64).sin();
                let y = yaw.to_radians() * (phase - 0.43 * i as f64).cos();
                result.push(Some(euler(p, y, 0.)));
            }
        } else {
            return None;
        }
        // The terminal follows its parent with no additional joint angle.
        result.push(None);
        Some(result)
    }
}
