//! Answering a query by walking rows.
//!
//! No posting list: rows are stored newest-first, so the default view stops after
//! forty matches; a numeric order stops once the page's worst row beats any
//! unopened block ([`zone_order`]); text orders read stored row lists.

mod bits;
mod cut;
mod needle;
mod plan;
mod relevance;
mod sieve;
mod sort;
mod test;
mod view;
mod walk;
pub(crate) use cut::Cut;
pub use needle::*;
pub use plan::*;
use relevance::*;
pub(crate) use sieve::Sieve;
pub use sort::*;
pub(crate) use test::*;
pub use view::*;
pub use walk::*;

#[cfg(test)]
mod tests;
