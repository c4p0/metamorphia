//! Point-driven image morphing.
//!
//! For a morph position `t`, every control point is interpolated between its place in image A
//! and in image B. Two thin-plate splines map that intermediate shape back to each image, both
//! images are resampled through them, and the results are blended.
//!
//! Coordinates are pixels, origin at the top left, `y` down. The centre of the first pixel is
//! `(0.5, 0.5)`. Pixels are linear-light, premultiplied RGBA `f32`.
#![forbid(unsafe_code)]

pub mod field;
pub mod image;
pub mod morph;
pub mod points;
pub mod sample;
pub mod tps;

pub use field::{FoldReport, Lattice, WarpField};
pub use glam::DVec2;
pub use image::Image;
pub use morph::{MorphError, MorphParams, MorphWarps, counterpart, render, row_renderer};
pub use points::{EdgeMode, FitMode, MorphSpec, PinMode, PointPair, Side};
pub use sample::Filter;
pub use tps::ThinPlateSpline;
