//! A file that is neither text nor a document, by what its own bytes say it
//! is: a program, a compiled part of one, or — when nothing here knows it —
//! what can be seen in it.

use scour_flow::Flow;

use crate::ends::Ends;

/// What can be shown of a file `len` bytes long, from `bytes`: all of it, or
/// as much of its start as of its end. Always something: a file its reader
/// finds broken is shown as an unknown one is.
pub fn seen(bytes: &[u8], len: u64) -> Flow {
    let b = Ends::of(bytes, len);
    match crate::program::flow(&b) {
        Some(Ok(flow)) => flow,
        _ => crate::raw::flow(&b),
    }
}
