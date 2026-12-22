//! Glyphstack generator: 3D model -> voxels -> smooth slices -> COLRv1 variable font.
pub mod contour;
pub mod font;
pub mod load;
pub mod mesh;
pub mod parts;
pub mod project;
pub mod sfnt;
pub mod stack;
pub mod town;
pub mod voxel;
pub mod woff2;

pub type Result<T> = std::result::Result<T, String>;
