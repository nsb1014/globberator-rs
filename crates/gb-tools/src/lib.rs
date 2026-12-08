//! Commands over recipes and assets. Every command returns JSON, so the CLI
//! and the MCP server share one implementation.
pub mod pipeline;
pub mod validate;

pub use pipeline::{build_asset, BuildOptions, BuildResult};
