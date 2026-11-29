//! Sound and video, searched by what they say of themselves: their tags, and
//! a film's subtitles.

use crate::scan::{Options, Outcome, Skip};
use crate::texts::{Doc, DocText, Texts, extension_of, unopened};
use crate::{Pattern, zip::search_whole};
use std::path::Path;

/// A sound's or a video's tags, one field a line, and a film's subtitles, a
/// line a line, searched as its words; one with none is passed by as a
/// picture is. `fresh`: a film's subtitles not kept may be read now.
pub(crate) fn tagged(
    path: &Path,
    pattern: &Pattern,
    options: &Options,
    texts: Option<&dyn Texts>,
    fresh: bool,
) -> Outcome {
    let opened = crate::read::open_quietly(path).and_then(|f| Ok((f.metadata()?.len(), f)));
    let (len, file) = match opened {
        Ok(pair) => pair,
        Err(e) => return Outcome::Unreadable(e.kind()),
    };
    // What is read here is let go of after, as any file a search reads.
    let _passing = crate::pages::Passing::new(&file);
    let mut words = match scour_tags::read_from(&file, len) {
        Ok(info) => info.words(),
        Err(e) => return Outcome::Unreadable(e.kind()),
    };
    if let Some(lines) = subtitles(path, &file, texts, fresh) {
        if !words.is_empty() {
            words.push('\n');
        }
        words.push_str(&lines);
    }
    if words.is_empty() {
        Outcome::Skipped(Skip::HeaderOnly)
    } else {
        search_whole(&words, pattern, options)
    }
}

/// A Matroska film's subtitle lines: kept, or read through its cues — a few
/// megabytes in small reads, which only a disk that answers them quickly is
/// asked for — and kept then, so a film is read once.
fn subtitles(
    path: &Path,
    file: &std::fs::File,
    texts: Option<&dyn Texts>,
    fresh: bool,
) -> Option<String> {
    let extension = extension_of(path);
    if !matches!(extension.as_str(), "mkv" | "webm" | "mk3d") {
        return None;
    }
    let (size, mtime) = unopened(path)?;
    let doc = Doc {
        path,
        size,
        mtime,
        extension: &extension,
    };
    match texts.and_then(|t| t.kept(&doc)) {
        Some(DocText::Words(words)) => return Some(words),
        Some(DocText::NoText | DocText::Broken) => return None,
        None if !fresh => return None,
        None => {}
    }
    let lines = scour_tags::subtitles_of(file).ok()?;
    let words: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    let words = words.join("\n");
    let kept = if words.is_empty() {
        DocText::NoText
    } else {
        DocText::Words(words.clone())
    };
    if let Some(t) = texts {
        t.keep(&doc, &kept);
    }
    (!words.is_empty()).then_some(words)
}
