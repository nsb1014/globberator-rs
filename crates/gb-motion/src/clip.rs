use gb_core::math::*;
use serde_json::Value;

#[derive(Clone, Debug)]
pub enum Channel { Rotation(Vec<[f32; 4]>), Translation(Vec<[f32; 3]>), Scale(Vec<[f32; 3]>) }

#[derive(Clone, Debug)]
pub struct Track { pub bone: usize, pub channel: Channel }

/// A baked clip: shared key times, per-bone tracks, and its report.
#[derive(Clone, Debug)]
pub struct Clip { pub name: String, pub duration: f64, pub times: Vec<f32>, pub tracks: Vec<Track>, pub report: Value }

impl Clip {
    /// Linear sample of every track at time t (clamped), slerp for rotations.
    pub fn sample(&self, t: f64, q: &mut [Quat], p: &mut [V3], sc: &mut [V3]) {
        let n = self.times.len();
        let t = clamp(t, 0.0, self.times[n - 1] as f64);
        let mut i = 0;
        while i + 1 < n - 1 && self.times[i + 1] as f64 <= t { i += 1; }
        let (a, b) = (self.times[i] as f64, self.times[(i + 1).min(n - 1)] as f64);
        let s = if b > a { (t - a) / (b - a) } else { 0.0 };
        let j = (i + 1).min(n - 1);
        for tr in &self.tracks {
            match &tr.channel {
                Channel::Rotation(v) => {
                    let qa = v[i].map(|x| x as f64);
                    let qb = v[j].map(|x| x as f64);
                    q[tr.bone] = quat_slerp(qa, qb, s);
                }
                Channel::Translation(v) => {
                    let pa = v[i].map(|x| x as f64);
                    let pb = v[j].map(|x| x as f64);
                    p[tr.bone] = lerp3(pa, pb, s);
                }
                Channel::Scale(v) => {
                    let pa = v[i].map(|x| x as f64);
                    let pb = v[j].map(|x| x as f64);
                    sc[tr.bone] = lerp3(pa, pb, s);
                }
            }
        }
    }
}
