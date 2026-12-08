//! Shared math, interpolation and the recipe model.
//!
//! Coordinates: creature units, Y up, +Z forward (the glTF front), +X to the
//! creature's left. All geometry math is f64; grids and meshes store f32.

pub mod math;
pub mod pchip;
pub mod recipe;
pub mod json;

pub use math::*;
pub use pchip::{linspace, Pchip};
pub use recipe::{Recipe, Spine, Frame, MountPoint, FORMAT};
