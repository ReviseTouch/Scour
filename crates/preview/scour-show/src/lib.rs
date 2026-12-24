//! The one door to what shows a file. A face asks here and nowhere else in
//! `crates/preview`: which of its readers a format needs is decided inside,
//! so a new format is one place's change.
//!
//! - [`page`]: for a browser, which draws much itself: bytes, or PNGs.
//! - [`panel`] and [`picture`]: for a window that is handed pixels.
//! - [`tile`]: a file's small picture, in a list.
//! - [`pages`]: a document page by page, for both.
//!
//! Input is a [`File`]. The caller owns whether it may be read at all.

pub mod page;
pub mod panel;
pub mod picture;
pub mod tile;

#[cfg(test)]
mod tests;

/// A document's pages: counted, then drawn one at a time.
pub use scour_preview::doc as pages;
/// What a service said of a file, and a machine's means of showing more.
pub use scour_preview::{Look, Means, means, quicklook};
/// The bytes themselves, for a face that sends them on.
pub use scour_preview::{len_of, parse_range, text_near, whole_len, write_span};

/// What an archive holds, listed.
pub use scour_extract as extract;
/// A file out of an archive, unpacked for as long as it is looked at.
pub use scour_extract::member;
/// What a file's name and first bytes say it is, in words.
pub use scour_filetype as filetype;
/// A document as it flows.
pub use scour_flow as flow;
/// Sound and video, played.
pub use scour_media as media;
/// The drawers of a picture and of an SVG by themselves, for a face that asks
/// its system first: the phone.
pub use scour_preview::{pages::svg_fitting, picture as drawn};
/// What a sound or a video says of itself.
pub use scour_tags as tags;
/// The desktop's thumbnails and its icons.
pub use scour_thumbs as thumbs;

use std::path::Path;

/// One file to show.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    /// What it is listed as, which its thumbnails are kept by.
    pub name: &'a str,
    /// Where its bytes are: elsewhere than `name` once out of an archive.
    pub path: &'a Path,
    /// `name` is one inside an archive, so the desktop has no picture of it.
    pub member: bool,
    /// Its name is a video's.
    pub video: bool,
}

/// The format table's row for a name.
fn format(name: &str) -> Option<&'static scour_formats::Format> {
    name.rsplit_once('.')
        .and_then(|(_, e)| scour_formats::of(e))
}
