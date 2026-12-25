//! The MetaMorphia desktop application.
#![forbid(unsafe_code)]

mod app;
mod canvas;
mod document;
mod picture;
mod preview;
mod tasks;

pub use app::{Action, App};
pub use document::Document;
