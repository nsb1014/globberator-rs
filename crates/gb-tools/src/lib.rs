//! Commands over recipes and assets. Every command returns JSON, so the CLI
//! and the MCP server share one implementation.
pub mod pipeline;
pub mod validate;
pub mod library;
pub mod jsfmt;
pub mod ops;
pub mod render;
pub mod gates;
pub mod run;
pub mod cmd;
pub mod diag;
pub mod animations;
pub mod rom;
pub mod project;
pub mod presets;
pub mod inspect;
pub mod optimize;

pub use pipeline::{build_asset, BuildOptions, BuildResult};
