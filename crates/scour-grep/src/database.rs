//! A SQLite database searched by its rows, a row a line with its table and
//! columns named, rather than passed by as a binary file. Its words are kept
//! as a document's text is, until the file changes.

use crate::texts::{Doc, DocText, Texts, extension_of};
use std::fs::File;
use std::path::Path;

/// Words taken from one database at most.
const MOST_TEXT: usize = 64 << 20;

/// A SQLite database by its name, as the format table has it: looked for
/// among what is kept before the file is opened.
pub(crate) fn named(extension: &str) -> bool {
    scour_formats::of(extension).is_some_and(|f| f.like == "sqlite")
}

/// What is kept of the database at `path`, opened as `file`; with the key
/// it is kept under, to keep what is read now.
pub(crate) fn kept(
    path: &Path,
    file: Option<&File>,
    texts: Option<&dyn Texts>,
) -> (Option<DocText>, Option<(u64, i64)>) {
    let stat = file.and_then(|f| f.metadata().ok()).map(|m| {
        let mtime = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i64);
        (m.len(), mtime)
    });
    let found = match (texts, stat) {
        (Some(t), Some((size, mtime))) => t.kept(&Doc {
            path,
            size,
            mtime,
            extension: &extension_of(path),
        }),
        _ => None,
    };
    (found, stat)
}

/// The rows of the database in `bytes` as words, kept under `stat` if given.
pub(crate) fn read(
    path: &Path,
    bytes: Vec<u8>,
    stat: Option<(u64, i64)>,
    texts: Option<&dyn Texts>,
) -> DocText {
    let text = match scour_extract::database_words(bytes, MOST_TEXT) {
        Ok(words) if words.chars().any(char::is_alphanumeric) => DocText::Words(words),
        Ok(_) => DocText::NoText,
        Err(_) => DocText::Broken,
    };
    if let (Some(t), Some((size, mtime))) = (texts, stat) {
        t.keep(
            &Doc {
                path,
                size,
                mtime,
                extension: &extension_of(path),
            },
            &text,
        );
    }
    text
}
