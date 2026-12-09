//! Procedural motion: posing, IK, quadruped gaits, idle, sniff, ear springs,
//! baking to keyframes, clip sampling and skinning.
pub mod pose;
pub mod clip;
pub mod quadruped;
pub mod skinning;
pub mod dynamics;
pub mod anim;

pub use pose::{Poser, align_quat, two_bone, euler_xyz};
pub use clip::{Clip, Track, Channel};
pub use quadruped::{build_clips, describe_rig, default_specs, dynamic_chains, gait_events, is_compat, Rig};
pub use skinning::{skin_vertices, pose_at};
