//! CPU renderer for review: perspective rasterizer with a hemisphere + sun
//! light, sun shadow map, ground shadow and grid (matching the old browser
//! viewer), plus labelled contact sheets, frame strips, weight heat maps and
//! MP4 encoding through ffmpeg. No GPU, no window.
pub mod image;
pub mod font;
pub mod raster;
pub mod view;
pub mod scene;
pub mod video;

pub use image::Image;
pub use raster::{render, RenderMesh, Textures, Options};
pub use view::{camera_for, Camera, VIEWS};
pub use scene::{Scene, from_asset, GlbAsset};
pub use image::contact_sheet;
