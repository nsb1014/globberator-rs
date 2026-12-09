//! Recipe model and the spine frame every part mounts to.
//!
//! A spine station is `{id, y, z, w, h}` on the midline, with w and h the
//! half-width and half-height of the trunk cross-section. A mount is
//! `{bind: [stationA, stationB, t], theta, depth}`: the point at t between two
//! stations pushed out toward angle theta (0 = left side, 90 = top, -90 =
//! belly) by `depth` of the local radius.
use crate::json;
use crate::math::*;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const FORMAT: &str = "globberator3js.recipe";

/// A recipe is kept as JSON so tools can edit any field; typed views are
/// built on demand.
#[derive(Clone, Debug)]
pub struct Recipe(pub Value);

impl Recipe {
    pub fn from_value(v: Value) -> Result<Self> {
        let r = Recipe(v);
        r.validate()?;
        Ok(r)
    }
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        Self::from_value(serde_json::from_str(&text)?)
    }
    pub fn get(&self, key: &str) -> &Value { self.0.get(key).unwrap_or(&Value::Null) }
    pub fn name(&self) -> &str { json::s(&self.0, "name").unwrap_or("creature") }
    pub fn limbs(&self) -> &[Value] { json::arr(&self.0, "limbs") }
    pub fn parts(&self) -> &[Value] { json::arr(&self.0, "parts") }

    pub fn validate(&self) -> Result<()> {
        if json::s(&self.0, "format") != Some(FORMAT) { bail!("expected a {FORMAT} recipe"); }
        let spine = json::arr(&self.0, "spine");
        if spine.len() < 2 { bail!("recipe needs at least two spine stations"); }
        let mut ids = HashSet::new();
        for s in spine {
            let id = json::s(s, "id").unwrap_or("");
            if !ids.insert(id.to_string()) { bail!("duplicate spine station {id}"); }
        }
        let mut uids = HashSet::new();
        for item in self.limbs().iter().chain(self.parts()) {
            let uid = json::s(item, "uid").ok_or_else(|| anyhow!("every limb and part needs a uid"))?;
            if !uids.insert(uid.to_string()) { bail!("duplicate uid {uid}"); }
        }
        Ok(())
    }

    pub fn spine(&self) -> Result<Spine> {
        let st = json::arr(&self.0, "spine").iter().map(|s| Station {
            id: json::s(s, "id").unwrap_or("").to_string(),
            y: json::f(s, "y", 0.0), z: json::f(s, "z", 0.0),
            w: json::f(s, "w", 0.0), h: json::f(s, "h", 0.0),
        }).collect();
        Ok(Spine::new(st))
    }
}

#[derive(Clone, Debug)]
pub struct Station { pub id: String, pub y: f64, pub z: f64, pub w: f64, pub h: f64 }
impl Station { pub fn p(&self) -> V3 { [0.0, self.y, self.z] } }

#[derive(Clone, Debug)]
pub struct Frame { pub center: V3, pub tangent: V3, pub lateral: V3, pub up: V3, pub w: f64, pub h: f64 }

#[derive(Clone, Debug)]
pub struct MountPoint { pub point: V3, pub frame: Frame }

#[derive(Clone, Debug)]
pub struct Spine {
    pub stations: Vec<Station>,
    index: HashMap<String, usize>,
    pub arc: Vec<f64>,
}

impl Spine {
    pub fn new(stations: Vec<Station>) -> Self {
        let index = stations.iter().enumerate().map(|(i, s)| (s.id.clone(), i)).collect();
        let mut arc = vec![0.0];
        for i in 1..stations.len() {
            let d = len(sub(stations[i].p(), stations[i - 1].p()));
            arc.push(arc[i - 1] + d);
        }
        Spine { stations, index, arc }
    }
    pub fn length(&self) -> f64 { *self.arc.last().unwrap() }

    /// Station pair and interpolation fraction at a normalized arc length.
    pub fn bind_for_u(&self, u: f64) -> Value {
        let s = clamp(u, 0.0, 1.0) * self.length();
        let mut i = 0;
        while i < self.arc.len() - 2 && self.arc[i + 1] < s { i += 1; }
        let (a, b) = (self.arc[i], self.arc[i + 1]);
        serde_json::json!([self.stations[i].id, self.stations[i+1].id,
            round_dp(if b > a { (s-a)/(b-a) } else { 0.0 }, 4)])
    }
    pub fn station(&self, id: &str) -> Result<usize> {
        match id {
            "@front" => Ok(self.stations.len() - 1),
            "@rear" => Ok(0),
            _ => self.index.get(id).copied().ok_or_else(|| anyhow!("unknown spine station {id}")),
        }
    }
    pub fn tangent(&self, i: usize) -> V3 {
        let n = self.stations.len();
        let a = self.stations[i.saturating_sub(1)].p();
        let b = self.stations[(i + 1).min(n - 1)].p();
        norm(sub(b, a))
    }
    pub fn frame_at(&self, bind: &Value) -> Result<Frame> {
        let b = bind.as_array().ok_or_else(|| anyhow!("mount.bind must be [a, b, t]"))?;
        let ia = self.station(b.first().and_then(Value::as_str).unwrap_or(""))?;
        let ib = self.station(b.get(1).and_then(Value::as_str).unwrap_or(""))?;
        let t = b.get(2).and_then(Value::as_f64).unwrap_or(0.0);
        let (a, bb) = (&self.stations[ia], &self.stations[ib]);
        let center = [0.0, lerp(a.y, bb.y, t), lerp(a.z, bb.z, t)];
        let (ta, tb) = (self.tangent(ia), self.tangent(ib));
        let tangent = norm([0.0, lerp(ta[1], tb[1], t), lerp(ta[2], tb[2], t)]);
        let lateral = [1.0, 0.0, 0.0];
        let up = norm(cross(tangent, lateral));
        Ok(Frame { center, tangent, lateral, up, w: lerp(a.w, bb.w, t), h: lerp(a.h, bb.h, t) })
    }
    pub fn mount_point(&self, mount: &Value, side: f64) -> Result<MountPoint> {
        let f = self.frame_at(mount.get("bind").unwrap_or(&Value::Null))?;
        let theta = json::f(mount, "theta", 0.0) * std::f64::consts::PI / 180.0;
        let depth = json::f(mount, "depth", 0.0);
        let off = add(scale(f.lateral, theta.cos() * f.w * depth * side), scale(f.up, theta.sin() * f.h * depth));
        Ok(MountPoint { point: add(f.center, off), frame: f })
    }
    /// Arc-length parameter of the closest point on the spine polyline.
    pub fn project(&self, p: V3) -> f64 {
        let mut best = f64::INFINITY;
        let mut best_s = 0.0;
        let s = &self.stations;
        for i in 0..s.len() - 1 {
            let a = s[i].p();
            let ab = sub(s[i + 1].p(), a);
            let l2 = dot(ab, ab);
            let mut t = if l2 > 0.0 { dot(sub(p, a), ab) / l2 } else { 0.0 };
            t = clamp(t, 0.0, 1.0);
            let q = add(a, scale(ab, t));
            let d = len(sub(p, q));
            if d < best {
                best = d;
                best_s = self.arc[i] + t * (self.arc[i + 1] - self.arc[i]);
            }
        }
        best_s
    }
    pub fn arc_of(&self, id: &str) -> Result<f64> { Ok(self.arc[self.station(id)?]) }
}
