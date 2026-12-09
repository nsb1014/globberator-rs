//! Part generators. A recipe names parts by library id; each id maps to a
//! generator that turns the part's parameters into clay primitives, direct
//! meshes, bones and contact points. Specs live in library/parts/<id>.json.
pub mod body;
pub mod limb;
pub mod paw;
pub mod head;
pub mod ear;
pub mod blob;
pub mod prims;
pub mod library;

use gb_clay::Prim;
use gb_core::V3;

#[derive(Clone, Debug)]
pub struct BoneSpec { pub name: String, pub parent: Option<String>, pub position: V3, pub leaf: bool }
impl BoneSpec {
    pub fn new(name: &str, parent: Option<&str>, position: V3) -> Self {
        BoneSpec { name: name.into(), parent: parent.map(Into::into), position, leaf: false }
    }
}

/// A mesh built directly (features thinner than a voxel), skinned explicitly.
#[derive(Clone, Debug)]
pub struct DirectMesh {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub weights: Vec<Vec<(String, f64)>>,
    pub tone: Option<f64>,
}

#[derive(Default)]
pub struct PartOut {
    pub primitives: Vec<Prim>,
    pub meshes: Vec<DirectMesh>,
    pub bones: Vec<BoneSpec>,
    pub contacts: Vec<(String, V3)>,
    pub pitch: Option<f64>,
    /// Capability motion data for the animator (library parts: cap, frame, hinges).
    pub anim: Option<serde_json::Value>,
}

pub const BODY_IDS: &[&str] = &["spine_body", "profile_body"];
pub const LIMB_IDS: &[&str] = &["chain"];
pub const TIP_IDS: &[&str] = &["paw_digitigrade"];
pub const PART_IDS: &[&str] = &["profile_head", "drop_ear", "blob", "prims"];

pub fn implemented() -> Vec<&'static str> {
    let mut v: Vec<&str> = BODY_IDS.iter().chain(TIP_IDS).chain(PART_IDS).copied().collect();
    v.sort();
    v
}

pub fn missing(kind: &str, id: &str, table: &[&str]) -> anyhow::Error {
    anyhow::anyhow!("no {kind} generator for part \"{id}\" yet (spec: library/parts/{id}.json). Implemented {kind}s: {}", table.join(", "))
}
