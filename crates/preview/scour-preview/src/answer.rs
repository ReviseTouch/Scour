//! Everything a face is told of a file before it draws: [`look_near`]'s
//! answer, with what needs more than a glance at it — a document read by a
//! process outside this one, what it holds, whether it plays.
//!
//! Asked by the program that answers for the faces. It runs no plugin and
//! starts no reader: the caller hands its own over as [`Documents`].

use crate::{Look, look_near, office};
use scour_flow::Flow;
use std::path::Path;

/// Reads the documents this process does not — PDF, legacy Office, a word
/// processor's as it flows — somewhere a broken one can do no harm.
pub trait Documents {
    /// The words of a legacy Office document; None for anything else.
    fn words(&self, path: &Path) -> Option<String>;
    /// The document as it flows, or why it cannot be drawn.
    fn flow(&self, path: &Path) -> Result<Flow, String>;
}

/// One file asked about.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// Where its bytes are.
    pub path: &'a Path,
    /// What it is called: not `path` when it was unpacked to be looked at.
    pub name: &'a str,
    pub is_dir: bool,
    /// `audio` or `video` when its name says it plays, else empty.
    pub plays: &'static str,
    /// Text around this byte, or this line counted from one.
    pub at: Option<u64>,
    pub line: Option<u64>,
}

/// How much of a legacy Office document's words is shown: what
/// [`crate::look_at`] shows of a newer one's.
const WORDS: usize = 128 * 1024;

/// What can be shown of `asked`, whole: see [`Look`].
pub fn answer(asked: Asked<'_>, documents: Option<&dyn Documents>) -> Look {
    let Asked { path, is_dir, .. } = asked;
    let mut look = look_near(path, is_dir, asked.at, asked.line);
    if is_dir {
        return look;
    }
    // A legacy Office document with no pages drawn: its words from outside,
    // as a newer one's come from the reader in this process.
    if look.head.is_empty()
        && office::is_office(path)
        && !office::can_convert()
        && let Some(words) = documents.and_then(|d| d.words(path))
    {
        let end = words.floor_char_boundary(WORDS);
        look.cut = end < words.len();
        look.head = words[..end].to_owned();
        look.shape = "text".to_owned();
        look.kind = "text/plain".to_owned();
    }
    look.opens = scour_extract::opens(path);
    look.media = plays(asked, &look).to_owned();
    look.flow = flows(asked, &look, documents.is_some());
    look.seen = documents.is_some() && nothing_else(path, &look);
    look
}

/// Whether nothing of it is shown any other way: not its bytes, not as a
/// document or a folder, not played, and drawn by no reader of pictures.
fn nothing_else(path: &Path, look: &Look) -> bool {
    look.shape == "none"
        && look.len > 0
        && look.head.is_empty()
        && look.media.is_empty()
        && !look.flow
        && !look.opens
        && !office::is_office(path)
        && !scour_formats::of_path(path)
            .is_some_and(|f| f.thumb || (f.direct && crate::picture::draws_this(path)))
}

/// A database or an archive no reader is named for, by its bytes.
fn nameless(path: &Path) -> Option<Result<Flow, String>> {
    let named = scour_extract::format_of(path).is_some_and(|f| f.flows);
    (!named)
        .then(|| scour_extract::listing_by_bytes(path))?
        .filter(Result::is_ok)
}

/// Whether it is drawn as it flows: where its pages are not made, and with
/// something to read it — a listing is read in this process and needs none.
fn flows(asked: Asked<'_>, look: &Look, documents: bool) -> bool {
    let Some(f) = scour_extract::format_of(asked.path).filter(|f| f.flows) else {
        return false;
    };
    // Its folders are its preview; an Arch package has a card before them.
    let folders_only = look.opens
        && (matches!(f.like, "zip" | "7z" | "rar")
            || (f.like == "tar" && !asked.name.to_ascii_lowercase().contains(".pkg.tar.")));
    !folders_only
        && !(f.converts && office::can_convert())
        // A name others use for binaries, `libc.so.6`, only when it is text.
        && (!f.text_only || look.shape == "text")
        && (documents || scour_extract::lists(asked.path))
}

/// As what it plays: by its name, or by its first bytes where nothing else is
/// shown of it.
fn plays(asked: Asked<'_>, look: &Look) -> &'static str {
    if !asked.plays.is_empty() || look.shape != "none" || !look.head.is_empty() {
        return asked.plays;
    }
    match scour_tags::sniff(asked.path) {
        Some(scour_tags::Kind::Audio) => "audio",
        Some(scour_tags::Kind::Video) => "video",
        _ => "",
    }
}

/// `path` as a face draws it: what it holds as one sheet when `archive`, its
/// listing where this process reads one, else what `documents` makes of it.
pub fn flow(path: &Path, archive: bool, documents: Option<&dyn Documents>) -> Result<Flow, String> {
    if archive {
        scour_extract::entries_of(path)
    } else if scour_extract::lists(path) {
        scour_extract::listing_of(path)
    } else if let Some(listed) = nameless(path) {
        listed
    } else {
        documents
            .ok_or("no extractor is installed to read documents")?
            .flow(path)
    }
}
