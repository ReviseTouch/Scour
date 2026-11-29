//! Databases, searched when they are asked for: SQLite and dBase by their
//! rows, a row a line with its table and columns named; any other kind the
//! format table names by the text in it. A large one is read through, not
//! held. Their words are kept as a document's text is, until the file changes.

use crate::excerpt::Kind;
use crate::texts::{Doc, DocText, Texts, extension_of};
use std::fs::File;
use std::io::{Cursor, Seek, SeekFrom};
use std::path::Path;

/// Words taken from one database at most.
const MOST_TEXT: usize = 64 << 20;

/// How a database is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Sqlite,
    Dbase,
    /// Its runs of text: Access, MySQL, Berkeley DB, LevelDB, any other.
    Runs,
}

/// A database by its name, as the format table has it.
pub(crate) fn named(extension: &str) -> bool {
    scour_formats::of(extension).is_some_and(|f| f.database)
}

/// How the file `head` opens, named `extension`, is read as a database: a
/// SQLite file whatever its name (Chrome's `History` has none), the rest by
/// theirs. One named so whose bytes are text is read as text, as before.
pub(crate) fn shape(extension: &str, head: &[u8]) -> Option<Shape> {
    if head.starts_with(b"SQLite format 3\0") {
        return Some(Shape::Sqlite);
    }
    if !named(extension) {
        return None;
    }
    if extension == "dbf" && scour_extract::is_dbase(head) {
        return Some(Shape::Dbase);
    }
    (Kind::sniff(head) == Kind::Binary).then_some(Shape::Runs)
}

/// The size and time of `file`: the key its words are kept under.
pub(crate) fn stat(file: &File) -> Option<(u64, i64)> {
    let m = file.metadata().ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64);
    Some((m.len(), mtime))
}

fn doc<'a>(path: &'a Path, extension: &'a str, (size, mtime): (u64, i64)) -> Doc<'a> {
    Doc {
        path,
        size,
        mtime,
        extension,
    }
}

/// What is kept of the database at `path`, under `stat`.
pub(crate) fn kept(
    path: &Path,
    stat: Option<(u64, i64)>,
    texts: Option<&dyn Texts>,
) -> Option<DocText> {
    let extension = extension_of(path);
    texts?.kept(&doc(path, &extension, stat?))
}

/// Where its words are read from.
pub(crate) enum From<'a> {
    /// The file, read from its start: through, a page or a chunk at a time.
    Disk(&'a File),
    /// All its bytes, here already.
    Held(&'a [u8]),
}

/// The words of a database of `shape`, kept under `stat` if given.
pub(crate) fn read(
    shape: Shape,
    path: &Path,
    from: From<'_>,
    stat: Option<(u64, i64)>,
    texts: Option<&dyn Texts>,
) -> DocText {
    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let words = match from {
        From::Disk(file) => file
            .try_clone()
            .map_err(|e| e.to_string())
            .and_then(|mut f| {
                f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                words(shape, Source::File(f), &name)
            }),
        From::Held(bytes) => words(shape, Source::Bytes(bytes), &name),
    };
    let text = match words {
        Ok(w) if w.chars().any(char::is_alphanumeric) => DocText::Words(w),
        Ok(_) => DocText::NoText,
        Err(_) => DocText::Broken,
    };
    if let (Some(t), Some(stat)) = (texts, stat) {
        let extension = extension_of(path);
        t.keep(&doc(path, &extension, stat), &text);
    }
    text
}

enum Source<'a> {
    File(File),
    Bytes(&'a [u8]),
}

fn words(shape: Shape, source: Source<'_>, name: &str) -> Result<String, String> {
    match (shape, source) {
        (Shape::Sqlite, Source::File(f)) => scour_extract::database_words_of_file(f, MOST_TEXT),
        (Shape::Sqlite, Source::Bytes(b)) => scour_extract::database_words(b.to_vec(), MOST_TEXT),
        (Shape::Dbase, Source::File(f)) => {
            scour_extract::dbase_words(std::io::BufReader::new(f), name, MOST_TEXT)
        }
        (Shape::Dbase, Source::Bytes(b)) => {
            scour_extract::dbase_words(Cursor::new(b), name, MOST_TEXT)
        }
        (Shape::Runs, Source::File(f)) => {
            scour_extract::strings(f, MOST_TEXT).map_err(|e| e.to_string())
        }
        (Shape::Runs, Source::Bytes(b)) => {
            scour_extract::strings(Cursor::new(b), MOST_TEXT).map_err(|e| e.to_string())
        }
    }
}
