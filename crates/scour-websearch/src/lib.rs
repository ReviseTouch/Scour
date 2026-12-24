//! What a query asks of the web, for the phone, where Scour stands in for a
//! launcher's search: the row that sends the words to a search engine when
//! the files and applications found are few, the row that opens an address
//! typed whole, and a sum worked out in place.
//!
//! **No network here.** Suggestions are an address to ask and a reader for
//! the answer; a face asks only when the person turned suggestions on, since
//! every letter typed would leave the phone.

mod calc;
mod engine;
mod offer;
mod suggest;

pub use calc::{evaluate, evaluate_with_percent, written};
pub use engine::{DEFAULT, ENGINES, Engine, FALLBACK, SYSTEM, encode, engine};
pub use offer::{FEW, Offer, address, offer};
pub use suggest::suggestions;
