//! Recipe → rest-pose skinned clay mesh.
//!
//! 1. Lay out the skeleton from the spine and every limb/part mount.
//! 2. Ask each part generator for primitives (and direct meshes).
//! 3. Smooth-union the primitives per shell and mesh each zero set.
//! 4. Skin each clay vertex by the primitives closest to it.
//! 5. Drop the asset so its lowest point rests on y = 0.
mod surface;
mod diffusion;
pub mod layout;
pub mod skin;
pub mod paint;
pub mod asset;

pub use layout::{layout, Layout, LimbEntry, PartEntry, TipContacts};
pub use asset::{assemble, volume_pivot, Asset, Bone, AssembleOptions};

pub const CLAY_TONE: f64 = 0.55;
pub const MAX_INFLUENCES: usize = 4;
