//! Sound and video, searched by what they say of themselves: their tags, and
//! a film's subtitles. Their words are kept as a document's text is, so a
//! file is read once and the next search does not open it.

use crate::scan::{Options, Outcome, Skip};
use crate::texts::{Doc, DocText, Texts, extension_of, unopened};
use crate::{Pattern, zip::search_whole};
use std::path::Path;

/// A sound's or a video's tags, one field a line, and a film's subtitles, a
/// line a line, searched as its words; one with none is passed by as a
/// picture is. `fresh`: a film's subtitles may be read now, which only a disk
/// that answers small reads quickly is asked for; a film read without them
/// is not kept, so that one read with them can be.
pub(crate) fn tagged(
    path: &Path,
    pattern: &Pattern,
    options: &Options,
    texts: Option<&dyn Texts>,
    fresh: bool,
) -> Outcome {
    let extension = extension_of(path);
    // No size and time: the reader may not read it, nor what is kept of it.
    let doc = unopened(path).map(|(size, mtime)| Doc {
        path,
        size,
        mtime,
        extension: &extension,
    });
    if let (Some(doc), Some(texts)) = (&doc, texts) {
        match texts.kept(doc) {
            Some(DocText::Words(words)) => return search_whole(&words, pattern, options),
            Some(_) => return Outcome::Skipped(Skip::HeaderOnly),
            None => {}
        }
    }
    let opened = crate::read::open_quietly(path).and_then(|f| Ok((f.metadata()?, f)));
    let (len, file) = match opened {
        Ok((meta, _)) if crate::read::in_the_cloud(&meta) => {
            return Outcome::Skipped(Skip::Offline);
        }
        Ok((meta, file)) => (meta.len(), file),
        Err(e) => return Outcome::Unreadable(e.kind()),
    };
    // What is read here is let go of after, as any file a search reads.
    let _passing = crate::pages::Passing::new(&file);
    let mut words = match scour_tags::read_from(&file, len) {
        Ok(info) => info.words(),
        Err(e) => return Outcome::Unreadable(e.kind()),
    };
    let film = matches!(extension.as_str(), "mkv" | "webm" | "mk3d");
    if film && fresh {
        let lines = scour_tags::subtitles_of(&file).unwrap_or_default();
        for line in lines {
            if !words.is_empty() {
                words.push('\n');
            }
            words.push_str(&line.text);
        }
    }
    if (!film || fresh)
        && let (Some(doc), Some(texts)) = (&doc, texts)
    {
        let kept = if words.is_empty() {
            DocText::NoText
        } else {
            DocText::Words(words.clone())
        };
        texts.keep(doc, &kept);
    }
    if words.is_empty() {
        Outcome::Skipped(Skip::HeaderOnly)
    } else {
        search_whole(&words, pattern, options)
    }
}
