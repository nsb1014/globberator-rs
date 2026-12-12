//! Keep surface connectivity independent of skeletal parenting. Even an
//! unboned part can be meshed separately while following its host bone.
use anyhow::{bail, Result};
use gb_core::{json, math::V3};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Surfaces {
    // (first primitive in instance, shell). Shell 0 is the main clay field.
    starts: Vec<(usize, usize)>,
    hosts: HashMap<(String, String), usize>,
    names: Vec<String>,
    mounts: HashMap<(String, String), (V3, String)>,
    pub continuous: HashSet<String>,
}

impl Surfaces {
    /// Record a boundary before a generator runs, so it includes its tips,
    /// subtractive primitives and everything else generated in this instance.
    pub fn begin(&mut self, item: &Value, suffix: &str, start: usize) -> Result<()> {
        let uid = json::s(item, "uid").unwrap();
        let host = json::s(item, "on").or_else(|| json::s(item, "onLimb"));
        let inherited = host
            .and_then(|h| {
                [suffix, "", "_L"]
                    .iter()
                    .find_map(|&side| self.hosts.get(&(h.into(), side.into())))
            })
            .copied()
            .unwrap_or(0);
        let shell = match item.get("surface") {
            None => inherited,
            Some(v) if v == "joined" => inherited,
            Some(v) if v == "continuous" => {
                self.continuous.insert(uid.into());
                inherited
            }
            Some(v) if v == "independent" => {
                self.names.push(format!("{uid}{suffix}"));
                self.names.len()
            }
            Some(_) => bail!("{uid}.surface must be joined, continuous or independent"),
        };
        self.hosts.insert((uid.into(), suffix.into()), shell);
        self.starts.push((start, shell));
        Ok(())
    }

    /// Built-in part entries expose one shared mount. Keep the actual frames
    /// inside an independent shell, so both sides carry their own children.
    pub fn remember(&mut self, uid: &str, suffix: &str, origin: V3, bone: &str) {
        if self.starts.last().is_some_and(|&(_, id)| id != 0) {
            self.mounts
                .insert((uid.into(), suffix.into()), (origin, bone.into()));
        }
    }

    pub fn mount(&self, uid: &str, suffix: &str) -> Option<&(V3, String)> {
        [suffix, "", "_L"]
            .iter()
            .find_map(|&side| self.mounts.get(&(uid.into(), side.into())))
    }

    pub fn finish(self, count: usize) -> (HashSet<String>, Vec<usize>, Vec<String>) {
        let mut ids = Vec::new();
        if !self.names.is_empty() {
            let mut previous = 0;
            for (start, id) in self.starts {
                ids.resize(start, previous);
                previous = id;
            }
            ids.resize(count, previous);
        }
        (self.continuous, ids, self.names)
    }
}
