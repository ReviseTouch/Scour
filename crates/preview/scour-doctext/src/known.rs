//! A file that is neither text nor a document, by what its own bytes say it
//! is: a program, a compiled part of one, a file packed on its own, a
//! compound file, or — when nothing here knows it — what can be seen in it.

use scour_flow::Flow;

use crate::ends::Ends;

type Reader = fn(&Ends) -> Option<Result<Flow, String>>;

/// The readers told apart by a file's first bytes, or its last.
const READERS: &[Reader] = &[crate::program::flow, crate::compound::flow];

/// What can be shown of a file `len` bytes long, from `bytes`: all of it, or
/// as much of its start as of its end. Always something: a file its reader
/// finds broken is shown as an unknown one is.
pub fn seen(bytes: &[u8], len: u64) -> Flow {
    let b = Ends::of(bytes, len);
    match crate::packed::flow(&b) {
        Some(Ok(flow)) => flow,
        _ => unpacked(&b),
    }
}

/// What a file unpacked from another is; one packed twice is not gone into.
pub(crate) fn unpacked(b: &Ends) -> Flow {
    READERS
        .iter()
        .find_map(|read| read(b))
        .and_then(Result::ok)
        .unwrap_or_else(|| crate::raw::flow(b))
}
