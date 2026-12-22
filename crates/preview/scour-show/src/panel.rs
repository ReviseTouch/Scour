//! A window's preview panel: what is drawn of a file and what must be asked
//! for first, given what the service said of it.

use crate::{File, Look, pages, picture, thumbs};

/// What the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// What it holds, as folders: it has no preview of its own.
    Folders,
    /// The words the service sent.
    Words,
    /// Pages or a picture, made off the drawing thread.
    Drawn {
        /// It is a picture itself, not a document or a film with one.
        picture: bool,
        /// Draw now, not once a thumbnail has come.
        now: bool,
        /// A thumbnailer is to be asked for one.
        ask: bool,
    },
    /// Nothing here draws it.
    Nothing,
}

/// The panel of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    pub plan: Plan,
    /// It has a preview, and opens as folders besides.
    pub opens: bool,
}

/// What the panel shows of `file`, `side` pixels wide. `plays`: `audio` or
/// `video` when a player stands over it.
pub fn of(file: File<'_>, look: &Look, plays: &str, side: u32) -> Panel {
    let File { name, path, .. } = file;
    // Pages a plugin makes come in over the service's words, which stand
    // until they do.
    let paged = pages::is_paged(path);
    let worded = look.shape == "text" && !look.head.is_empty();
    // A picture written as text: an X pixmap, an EPS with its preview.
    let drawn_text =
        !file.member && look.shape == "text" && scour_preview::picture::draws_this(path);
    let direct = picture::is_direct(name) || (file.member && look.shape == "image");
    let video = file.video || plays == "video" || look.media == "video";
    let has_own = look.flow
        || paged
        || drawn_text
        || direct
        || video
        || !look.media.is_empty()
        || !plays.is_empty()
        || worded
        || matches!(look.shape.as_str(), "image" | "pdf" | "audio" | "video");
    let opens = (look.opens && has_own) || file.member;
    let plan = if look.opens && !has_own {
        Plan::Folders
    } else if worded && !paged && !drawn_text {
        Plan::Words
    } else {
        let kept = !file.member && thumbs::cache::existing(name).is_some();
        let ask = !file.member
            && !thumbs::native::available()
            && !paged
            && wants_thumbnail(file, side, direct, kept)
            && thumbs::can_make(name);
        if direct || video || paged || kept || ask || thumbs::native::available() {
            Plan::Drawn {
                picture: look.shape == "image" || direct,
                now: !(ask && (direct || video)),
                ask,
            }
        } else {
            Plan::Nothing
        }
    };
    Panel { plan, opens }
}

/// A thumbnailer's picture would be the first one, or a better one than ours.
fn wants_thumbnail(file: File<'_>, side: u32, direct: bool, kept: bool) -> bool {
    let sharp = || side <= 1024 && thumbs::cache::existing_for(file.name, side).is_some();
    let slow = side <= 1024 && scour_preview::picture::prefers_system(file.path);
    ((!direct && !kept) || (slow && !sharp())) && !thumbs::cache::failure(file.name).is_file()
}

/// Whether a file of this name is drawn as it flows whatever its bytes say:
/// asked for beside the row being read, ahead of the hand.
pub fn flows(leaf: &str) -> bool {
    crate::format(leaf).is_some_and(|f| f.flows && !f.text_only)
}

/// The same, and nowhere shown as pages instead, so it can be asked for
/// before the service has said it flows.
pub fn flows_at_once(leaf: &str) -> bool {
    flows(leaf)
        && !(cfg!(any(windows, target_os = "macos"))
            && crate::format(leaf).is_some_and(|f| f.converts))
}
