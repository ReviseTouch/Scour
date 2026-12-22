//! The contract every part of Scour agrees on: [`types`] is the vocabulary —
//! entry, change, query, search — and [`traits`] the interfaces over them.
//!
//! No I/O, no search engine, no platform named. If an implementation crate
//! needs another implementation crate, the abstraction it needs belongs here.

/// Index paths and the operating system's, both ways: a name that is not
/// UTF-8 is carried in a private-use range and must be decoded to be opened.
mod accents;
mod own;
pub mod path;
pub mod text;
pub mod traits;
pub mod types;

pub use own::{Place, is_own};
pub use text::{Catalog, DefaultFolder, Folder, Unaccented};
pub use traits::{ChangeSink, EntrySink, Flow, Index, Source, WatchHandle};
pub use types::{
    AGE_BANDS, ApplyReport, Ast, Caps, Change, Cmp, Completion, CompletionKind, Coverage, DirUsage,
    Elsewhere, Entry, EntryId, Error, Facet, FacetBy, FacetGroup, FacetRequest, FacetResponse,
    FoundLine, Group, Hit, IndexStats, Key, Kind, LeftOut, MaintReport, Maintenance, Match, Meta,
    NumField, Owner, PAGE_ROWS, Page, PrefixSet, Reading, ReadingStage, Result, Role, ScanOptions,
    ScanReport, ScanRequest, SearchRequest, SearchResponse, Similar, SortKey, SourceId, SourceInfo,
    SourceKind, Span, Status, Subtree, TimeField, TreeNode, Unread, UsageRequest, UsageResponse,
    Walked, ext_of, ext_str, kind_of, mistakes_allowed, mode_string, owner_name, path_digest,
    runs_when_opened, under,
};

/// Write a line to stderr, carrying on if the write fails.
///
/// `eprintln!` panics on a failed write, and a long-lived service's stderr can
/// vanish at any moment; a thread that cannot report must still do its work.
#[macro_export]
macro_rules! note {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}
