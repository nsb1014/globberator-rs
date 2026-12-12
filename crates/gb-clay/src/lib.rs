//! Signed-distance clay: primitives, smooth-union field sampling, surface nets,
//! Taubin smoothing and triangulation.
pub mod prim;
pub mod field;
mod sparse;
pub mod mesh;
pub mod mesh_sdf;

pub use prim::{Prim, Shape, Ring, Owner, BoneWeights, Bounds};
pub use field::{Grid, Join, smin, staged, primitive_bounds, OUTSIDE};
pub use mesh::{surface_nets, quad_adjacency, taubin, triangulate, signed_volume, mesh_field, ClayMesh};
