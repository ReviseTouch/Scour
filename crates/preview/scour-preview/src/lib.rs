//! What can be shown of a file: text, image, audio, video, PDF, or nothing.
//!
//! Input is a path and whether it is a directory; nothing else about Scour is
//! known here. The caller owns two things: whether the path may be read at all
//! (nothing here checks) and the response headers.

mod helpers;
mod means;
mod read;
mod shape;
pub use helpers::*;
pub use means::*;
pub use read::*;
pub use shape::*;

pub mod answer;
pub mod djvu;
pub mod doc;
pub mod office;
pub mod pages;
mod pdf_macos;
mod pdf_win;
pub mod picture;
pub mod plugins;
mod ppm;
pub mod xps;

/// The model of what [`answer::flow`] hands back.
pub use scour_flow as flow;

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
mod tests;
