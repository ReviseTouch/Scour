//! Answering a query by walking rows.
//!
//! No posting list: rows are stored newest-first, so the default view stops after
//! forty matches; a numeric order stops once the page's worst row beats any
//! unopened block ([`zone_order`]); text orders read stored row lists.

mod bits;
mod count;
mod cut;
mod needle;
mod page;
mod paths;
mod plan;
mod relevance;
mod sieve;
mod sort;
mod stream;
mod test;
mod thread;
mod view;
mod walk;
use bits::places;
use count::{Reading, count_in};
pub(crate) use cut::Cut;
pub use needle::*;
use page::Page;
use paths::Paths;
pub use plan::*;
use relevance::*;
pub(crate) use sieve::Sieve;
pub use sort::*;
pub(crate) use test::*;
use thread::Walk;
pub use view::*;
pub use walk::*;

#[cfg(test)]
mod tests;
