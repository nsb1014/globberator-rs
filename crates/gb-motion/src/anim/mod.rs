//! The procedural animator: footprint
//! planning for any number of legs, slither, swim, flight, wings, parts and
//! role-based actions, recorded into looping clips.
pub mod animator;
mod bone_tracks;
mod fin_wave;
pub mod m3;
pub mod pose;
pub mod record;
pub mod rig;
pub mod solve;

pub use animator::{available_clips, Animator};
pub use rig::AnimRig;
