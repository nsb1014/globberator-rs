//! The procedural animator ported from globberator (Blender): footprint
//! planning for any number of legs, slither, swim, flight, wings, parts and
//! role-based actions, recorded into looping clips.
pub mod animator;
pub mod m3;
pub mod pose;
pub mod record;
pub mod rig;
pub mod solve;

pub use animator::{available_clips, Animator};
pub use rig::AnimRig;
