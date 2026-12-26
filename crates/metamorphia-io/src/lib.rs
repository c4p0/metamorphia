//! Image files and projects.
//!
//! PNG, JPEG and TIFF are read as sRGB with straight alpha; embedded ICC profiles are ignored for
//! now. EXR is read and written as linear, premultiplied floats.
#![forbid(unsafe_code)]

mod color;
mod files;
mod project;
mod sequence;

pub use color::{linear_to_srgb, srgb_to_linear};
pub use files::{Format, load, save};
pub use project::{Project, SCHEMA_VERSION};
pub use sequence::{Frame, Sequence};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File { path: String, source: std::io::Error },
    #[error("{path}: {source}")]
    Image { path: String, source: image::ImageError },
    #[error("{path}: {source}")]
    Json { path: String, source: serde_json::Error },
    #[error(transparent)]
    Morph(#[from] metamorphia_core::MorphError),
    #[error("{path}: the image is empty")]
    Empty { path: String },
    #[error("{path}: {width} x {height} pixels are too many")]
    TooLarge { path: String, width: u32, height: u32 },
    #[error("{0}: can't write this file type; use .png, .tif or .exr")]
    Format(String),
    #[error("{path}: project version {found} is newer than this program understands ({SCHEMA_VERSION})")]
    Version { path: String, found: u32 },
}
