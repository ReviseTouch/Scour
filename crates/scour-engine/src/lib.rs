//! What runs the thing: sources produce entries and changes, an index answers
//! questions about them, and this crate is what joins the two.
//!
//! It is handed a `Box<dyn Source>` and an `Arc<dyn Index>` and has no way to
//! discover that either is a filesystem or a tantivy index; `scourd` picks both.

mod content;
mod engine;
mod grep;
mod reconcile;
mod tree;
mod zips;

pub use engine::{
    COPIES_BUDGET, COPIES_LISTED, Copies, Engine, EngineOptions, Explained, Keeping, Reading,
    Tuning, Typos, tune,
};
pub use grep::{GrepAsk, Grepped, GreppedFile, LARGEST_DATABASE, LARGEST_READ};
