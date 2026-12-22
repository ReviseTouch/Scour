//! Offline file format and magic-byte identification encyclopedia.

mod catalog;
mod identify;
mod types;

pub use identify::{by_ext, by_magic, catalog_counts, identify};
pub use types::{Container, FileTypeInfo};
