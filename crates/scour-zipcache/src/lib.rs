//! Opt-in `.zip` Central Directory cache and streaming member content scanner.

mod cache;
mod eval;
mod persist;
mod scan;

pub use cache::{CachedZip, Member, ZipCache, ZipFile};
pub use eval::{MemberEval, compare_hits};
pub use scan::{Candidate, scan_candidates};
