//! Sound and video, searched by what they say of themselves: their tags.

use crate::scan::{Options, Outcome, Skip};
use crate::{Pattern, zip::search_whole};
use std::path::Path;

/// A sound's or a video's tags, one field a line, searched as its words; one
/// with none is passed by as a picture is.
pub(crate) fn tagged(path: &Path, pattern: &Pattern, options: &Options) -> Outcome {
    match scour_tags::read(path) {
        Ok(info) => {
            let words = info.words();
            if words.is_empty() {
                Outcome::Skipped(Skip::HeaderOnly)
            } else {
                search_whole(&words, pattern, options)
            }
        }
        Err(e) => Outcome::Unreadable(e.kind()),
    }
}
