//! A file's small picture, for a list: where it comes from, asked for every
//! row and so without opening the file, and then what it is.

use crate::picture::{self, Pixels};
use crate::{File, thumbs};
use std::path::{Path, PathBuf};

/// Where a row's small picture comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tile {
    /// The desktop has one: a PNG.
    Kept(PathBuf),
    /// The system makes one when asked, or failing that this program.
    System,
    /// Made in this program.
    Direct,
    /// A thumbnailer the service may run; its picture comes later.
    Asked,
    /// It has none.
    Nothing,
}

/// Where the small picture of `name` comes from; `kind` is its kind's token.
pub fn of(name: &str, kind: &str, video: bool) -> Tile {
    if thumbs::never_for(kind) {
        Tile::Nothing
    } else if picture::is_drawing(name) {
        Tile::Direct
    } else if let Some(png) = thumbs::cache::existing(name) {
        Tile::Kept(png)
    } else if thumbs::may_native(name, kind) {
        Tile::System
    } else if thumbs::may(name, kind) && !thumbs::cache::failure(name).is_file() {
        Tile::Asked
    } else {
        without_a_thumbnailer(name, video)
    }
}

/// The same once a thumbnailer made none.
pub fn without_a_thumbnailer(name: &str, video: bool) -> Tile {
    if video || picture::is_direct(name) {
        Tile::Direct
    } else {
        Tile::Nothing
    }
}

impl Tile {
    /// The picture, at most `side` pixels wide. May take a while: off the
    /// drawing thread.
    pub fn draw(&self, file: File<'_>, side: u32) -> Option<Pixels> {
        match self {
            Tile::Kept(png) => picture::kept(png),
            Tile::Direct => picture::direct(file, side),
            Tile::System => thumbs::native::picture_cached(file.path, side)
                .or_else(|| thumbs::native::picture(file.path, side))
                .and_then(picture::from_system)
                .or_else(|| picture::direct(file, side)),
            Tile::Asked | Tile::Nothing => None,
        }
    }
}

/// How large a small picture sent to a browser is.
const SENT: u32 = 256;

/// The desktop has a picture of `name` now.
pub fn is_kept(file: File<'_>, kind: &str) -> bool {
    !file.member && thumbs::has(file.name, kind)
}

/// It has none, but asking for one is worth it. Opens nothing.
pub fn may_be_made(file: File<'_>, kind: &str) -> bool {
    let File { name, .. } = file;
    !file.member
        && (thumbs::may(name, kind)
            || thumbs::may_native(name, kind)
            || (!thumbs::never_for(kind) && !thumbs::is_one(name) && may_make_alone(file)))
}

/// Its name says this program makes one with nothing of the machine's.
pub fn may_make_alone(file: File<'_>) -> bool {
    file.video || scour_preview::picture::draws(Path::new(file.name))
}

/// A picture of the file as a PNG where the desktop keeps none: the system's,
/// or one made here.
pub fn png(file: File<'_>) -> Option<Vec<u8>> {
    thumbs::native::available()
        .then(|| thumbs::native::png(file.path, SENT))
        .flatten()
        .or_else(|| {
            let drawn = scour_preview::picture::draw(file.path, SENT).or_else(|| {
                file.video
                    .then(|| picture::frame(file.path, SENT))
                    .flatten()
            })?;
            scour_preview::pages::png(&drawn)
        })
}

/// Whether [`png`] makes one, found out by making it.
pub fn can_make(file: File<'_>) -> bool {
    (thumbs::native::available() && thumbs::native::picture(file.path, SENT).is_some())
        || makes_alone(file)
}

/// Whether this program makes one with nothing of the machine's.
pub fn makes_alone(file: File<'_>) -> bool {
    scour_preview::picture::draws_this(file.path)
        || (file.video && picture::frame(file.path, 64).is_some())
}
