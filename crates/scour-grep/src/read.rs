//! One file, read a megabyte at a time and searched as it is read.

use std::fs::File;
use std::io::{Cursor, ErrorKind, Read};
use std::path::Path;

use memchr::{memchr_iter, memrchr};
use scour_extract::rtf_text;

use crate::class::{Signature, signature};
use crate::excerpt::{Hit, Kind, around};
use crate::pattern::Pattern;
use crate::scan::{Options, Outcome, Skip, outcome_of};
use crate::texts::{Doc, Texts, extension_of, handed_over};
use crate::zip::{ZipScratch, search_whole};

/// An RTF document's text is kept whole to be searched; past this it is cut.
const RTF_TEXT: usize = 64 << 20;
/// Read at once. A megabyte holds 98% of this machine's files whole.
const CHUNK: usize = 1 << 20;
/// Carried into the next read, so a find across the seam is still whole.
const KEEP: usize = 64 << 10;

/// Where a file's bytes come from: the file itself, or all of it already in
/// memory — read raw from the volume. Both are read a megabyte at a time, so
/// the two find the same.
enum Src<'a> {
    Disk(&'a mut File),
    Whole(Cursor<&'a [u8]>),
}

impl Read for Src<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Src::Disk(file) => file.read(buf),
            Src::Whole(bytes) => bytes.read(buf),
        }
    }
}

/// One thread's buffer, kept between files.
#[derive(Debug)]
pub(crate) struct Reader {
    buf: Vec<u8>,
    zip: ZipScratch,
    zip_on: bool,
    /// The system fetches nothing for this thread: see `alone`.
    alone: bool,
}

impl Reader {
    /// For the thread that asks, which from here on leaves files alone.
    pub(crate) fn of_this_thread() -> Reader {
        Reader {
            buf: Vec::new(),
            zip: ZipScratch::default(),
            zip_on: std::env::var_os("SCOUR_NO_ZIP").is_none(),
            alone: crate::alone::leave_files_alone(),
        }
    }

    /// What `path` holds of the pattern, and how many bytes it took to say.
    pub(crate) fn search(
        &mut self,
        path: &Path,
        pattern: &Pattern,
        opts: &Options,
        texts: Option<&dyn Texts>,
    ) -> (Outcome, u64) {
        let (mut file, file_len) = match open(path, opts.max_size, self.alone) {
            Ok(pair) => pair,
            Err(Refused::Skip(skip)) => return (Outcome::Skipped(skip), 0),
            Err(Refused::Io(kind)) => return (Outcome::Unreadable(kind), 0),
        };
        let _passing = crate::pages::Passing::new(&file);
        let found = self.search_in(Src::Disk(&mut file), file_len, path, pattern, opts, texts);
        found.expect("a file on disk is always read")
    }

    /// The same for a file whose bytes are all here: None when it needs the
    /// file itself — a document handed over, a ZIP too large for one read.
    pub(crate) fn search_bytes(
        &mut self,
        path: &Path,
        whole: &[u8],
        pattern: &Pattern,
        opts: &Options,
    ) -> Option<(Outcome, u64)> {
        let src = Src::Whole(Cursor::new(whole));
        self.search_in(src, whole.len() as u64, path, pattern, opts, None)
    }

    fn search_in(
        &mut self,
        mut file: Src<'_>,
        file_len: u64,
        path: &Path,
        pattern: &Pattern,
        opts: &Options,
        texts: Option<&dyn Texts>,
    ) -> Option<(Outcome, u64)> {
        let whole = match &file {
            Src::Whole(bytes) => Some(*bytes.get_ref()),
            Src::Disk(_) => None,
        };
        self.buf.resize(CHUNK, 0);
        let buf = &mut self.buf[..];
        let (mut filled, mut base, mut eof, mut total) = (0usize, 0u64, false, 0u64);
        let mut kind = None;
        let mut lines = Lines::default();
        let (mut hits, mut more) = (Vec::new(), false);
        loop {
            while filled < CHUNK && !eof {
                match file.read(&mut buf[filled..]) {
                    Ok(0) => eof = true,
                    Ok(n) => {
                        filled += n;
                        total += n as u64;
                        if file_len > 0 && total >= file_len {
                            eof = true;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Some((Outcome::Unreadable(e.kind()), total)),
                }
            }
            let hay = &buf[..filled];
            if base == 0 && !pattern.is_raw_bytes() {
                let extension = extension_of(path);
                let document = matches!(signature(hay), Some(Signature::Unread))
                    || (extension == "eml" && handed_over(&extension));
                // Handed over by its path: the reader opens it itself.
                if document && (whole.is_some() || texts.is_some()) {
                    let (Src::Disk(disk), Some(texts)) = (&mut file, texts) else {
                        return None;
                    };
                    let (outcome, extra) = self.document(
                        disk, file_len, filled, eof, path, &extension, texts, pattern, opts,
                    );
                    return Some((outcome, total + extra));
                }
                if opts.databases
                    && let Some(shape) = crate::database::shape(&extension, hay)
                {
                    let (outcome, extra) = self.database(
                        shape, &mut file, file_len, filled, eof, path, texts, pattern, opts,
                    );
                    return Some((outcome, total + extra));
                }
                match signature(hay) {
                    Some(Signature::Zip) if self.zip_on => {
                        let disk = match &mut file {
                            Src::Disk(disk) => Some(&mut **disk),
                            Src::Whole(_) if eof => None,
                            Src::Whole(_) => return None,
                        };
                        let (outcome, extra) = self
                            .zip
                            .search_file(disk, file_len, hay, eof, pattern, opts);
                        return Some((outcome, total + extra));
                    }
                    Some(Signature::Rtf) => {
                        let (outcome, extra) =
                            self.rtf(&mut file, file_len, filled, eof, pattern, opts);
                        return Some((outcome, total + extra));
                    }
                    Some(Signature::Media) => {
                        return Some((Outcome::Skipped(Skip::HeaderOnly), total));
                    }
                    Some(Signature::Unread) if !opts.binary => {
                        return Some((Outcome::Skipped(Skip::NoReader), total));
                    }
                    Some(Signature::Unread | Signature::Packed) => kind = Some(Kind::Binary),
                    _ => {}
                }
            }
            if base == 0 && pattern.at_start() {
                kind = Some(Kind::Binary);
            }
            let kind = *kind.get_or_insert_with(|| Kind::sniff(hay));
            // A run of bytes is looked for in binary files without being asked.
            if kind == Kind::Binary && !opts.binary && !pattern.is_raw_bytes() {
                return Some((Outcome::Skipped(Skip::Binary), total));
            }
            let cut = if eof { filled } else { seam(hay, kind) };
            for (start, end) in pattern.finds(kind, hay) {
                // Past the seam it is found again, whole, in the next read.
                if start >= cut && !eof {
                    break;
                }
                let line = (kind == Kind::Text).then(|| lines.at(path, whole, base, hay, start));
                // A second find on a line already shown is the same line again.
                if line.is_some() && hits.last().is_some_and(|last: &Hit| last.line == line) {
                    continue;
                }
                if hits.len() >= opts.hits_per_file {
                    more = true;
                    break;
                }
                let (text, at) = around(hay, start, end, kind, opts.excerpt);
                hits.push(Hit {
                    offset: base + start as u64,
                    line,
                    text,
                    at,
                    marks: vec![at],
                    text_len: None,
                });
            }
            // Anchored at offset zero: a later buffer cannot hold it.
            if eof || more || pattern.at_start() {
                break;
            }
            lines.pass(base, hay, cut);
            buf.copy_within(cut..filled, 0);
            filled -= cut;
            base += cut as u64;
        }
        let outcome = if hits.is_empty() && !more {
            Outcome::Clean
        } else {
            Outcome::Found { hits, more }
        };
        Some((outcome, total))
    }
}

/// The reader a document handed over by its first bytes needs, by the name
/// the extractor knows it by: its own extension when that names one; a PDF
/// whatever it is called; an OLE2 file under a newer Office name — a `.doc`
/// renamed `.docx` — the older one's. Otherwise the extension, which fails.
fn reader_for<'a>(head: &[u8], extension: &'a str) -> &'a str {
    if handed_over(extension) {
        return extension;
    }
    if head.starts_with(b"%PDF-") {
        return "pdf";
    }
    if head.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return match extension {
            "docx" | "docm" | "dotx" | "dotm" => "doc",
            "xlsx" | "xlsm" | "xltx" | "xltm" => "xls",
            "pptx" | "pptm" | "ppsx" | "potx" => "ppt",
            _ => extension,
        };
    }
    extension
}

impl Reader {
    /// A document handed over: read whole, given to `texts`, its words searched.
    #[allow(clippy::too_many_arguments)]
    fn document(
        &mut self,
        file: &mut File,
        file_len: u64,
        filled: usize,
        eof: bool,
        path: &Path,
        extension: &str,
        texts: &dyn Texts,
        pattern: &Pattern,
        opts: &Options,
    ) -> (Outcome, u64) {
        let mtime = file
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i64);
        let doc = Doc {
            path,
            size: file_len,
            mtime,
            extension: reader_for(&self.buf[..filled], extension),
        };
        // A name that is not a document's was not looked for in the kept
        // text before the file was opened: here, before it is read whole.
        // WhatsApp's sent documents, `DOC-20261128-WA0000.`, were read
        // again by every search (22 of 506 on a phone, 7 December).
        if !handed_over(extension)
            && let Some(kept) = texts.kept(&doc)
        {
            return (outcome_of(kept, pattern, opts), 0);
        }
        let (whole, extra) = match self.rest_of(&mut *file, file_len, filled, eof) {
            Ok(pair) => pair,
            Err(kind) => return (Outcome::Unreadable(kind), 0),
        };
        (outcome_of(texts.read(&doc, &whole), pattern, opts), extra)
    }

    /// The whole file: the first `filled` bytes from the buffer, the rest read.
    fn rest_of(
        &mut self,
        file: &mut dyn Read,
        file_len: u64,
        filled: usize,
        eof: bool,
    ) -> Result<(Vec<u8>, u64), ErrorKind> {
        let mut whole = self.buf[..filled].to_vec();
        if eof {
            return Ok((whole, 0));
        }
        let want = file_len.saturating_sub(filled as u64);
        let n = file
            .take(want)
            .read_to_end(&mut whole)
            .map_err(|e| e.kind())?;
        Ok((whole, n as u64))
    }

    /// A database: its kept words, or its words read now — through the file
    /// when it is on disk, from its bytes when they are all here.
    #[allow(clippy::too_many_arguments)]
    fn database(
        &mut self,
        shape: crate::database::Shape,
        file: &mut Src<'_>,
        file_len: u64,
        filled: usize,
        eof: bool,
        path: &Path,
        texts: Option<&dyn Texts>,
        pattern: &Pattern,
        opts: &Options,
    ) -> (Outcome, u64) {
        use crate::database::{From, kept, read, stat};
        let text = match file {
            Src::Disk(f) => {
                let stat = stat(f);
                match kept(path, stat, texts) {
                    Some(kept) => kept,
                    None => read(shape, path, From::Disk(f), stat, texts),
                }
            }
            Src::Whole(_) => {
                let (whole, _) = match self.rest_of(&mut *file, file_len, filled, eof) {
                    Ok(pair) => pair,
                    Err(kind) => return (Outcome::Unreadable(kind), 0),
                };
                read(shape, path, From::Held(&whole), None, texts)
            }
        };
        (
            outcome_of(text, pattern, opts),
            file_len.saturating_sub(filled as u64),
        )
    }

    /// An RTF document: the rest of it read, its text taken out and searched.
    /// The first `filled` bytes are in the buffer already.
    fn rtf(
        &mut self,
        file: &mut dyn Read,
        file_len: u64,
        filled: usize,
        eof: bool,
        pattern: &Pattern,
        opts: &Options,
    ) -> (Outcome, u64) {
        let (whole, extra) = match self.rest_of(file, file_len, filled, eof) {
            Ok(pair) => pair,
            Err(kind) => return (Outcome::Unreadable(kind), 0),
        };
        let mut text = String::new();
        rtf_text(&whole, &mut text, RTF_TEXT);
        (search_whole(&text, pattern, opts), extra)
    }
}

/// Where a full buffer is divided: after its last line when that is near the
/// end, so no line is searched in two halves; otherwise `KEEP` from the end.
fn seam(hay: &[u8], kind: Kind) -> usize {
    let floor = hay.len() - KEEP;
    match memrchr(b'\n', hay) {
        Some(i) if kind == Kind::Text && i + 1 >= floor => i + 1,
        _ => floor,
    }
}

/// Line numbers, counted only once something is found: a file without a find
/// pays nothing, and one with a find past its first megabyte is read again
/// up to it — few files, and in the page cache by then.
#[derive(Debug, Default)]
struct Lines {
    /// A position in the file, and the newlines before it.
    known: Option<(u64, u64)>,
}

impl Lines {
    /// `whole`: the file is all in memory, and its lines are counted there.
    fn at(&mut self, path: &Path, whole: Option<&[u8]>, base: u64, hay: &[u8], pos: usize) -> u64 {
        let (seen, count) = *self.known.get_or_insert_with(|| {
            let before = match whole {
                Some(all) => memchr_iter(b'\n', &all[..base as usize]).count() as u64,
                None => newlines_before(path, base),
            };
            (base, before)
        });
        let from = (seen - base) as usize;
        let count = count + memchr_iter(b'\n', &hay[from.min(pos)..pos]).count() as u64;
        self.known = Some(((base + pos as u64).max(seen), count));
        count + 1
    }

    /// The buffer is about to lose everything before `cut`.
    fn pass(&mut self, base: u64, hay: &[u8], cut: usize) {
        if let Some((seen, count)) = self.known {
            let from = ((seen - base) as usize).min(cut);
            let more = memchr_iter(b'\n', &hay[from..cut]).count() as u64;
            self.known = Some((base + cut as u64, count + more));
        }
    }
}

fn newlines_before(path: &Path, end: u64) -> u64 {
    let Ok(file) = File::open(path) else { return 0 };
    let (mut buf, mut count) = (vec![0u8; KEEP], 0u64);
    let mut file = file.take(end);
    while let Ok(n) = file.read(&mut buf) {
        if n == 0 {
            break;
        }
        count += memchr_iter(b'\n', &buf[..n]).count() as u64;
    }
    count
}

enum Refused {
    Skip(Skip),
    Io(ErrorKind),
}

/// Open to read, without being held by what is not a file — a pipe opened
/// plainly waits for a writer for ever — without following a link, whose
/// target is a file of its own, and without touching its read time.
///
/// `alone`: the system fetches nothing for this thread, so a file in the cloud
/// is told once it is open, and no other pays for being asked by its name.
fn open(path: &Path, max_size: u64, alone: bool) -> Result<(File, u64), Refused> {
    if !alone && in_the_cloud_before(path) {
        return Err(Refused::Skip(Skip::Offline));
    }
    let file = open_quietly(path).map_err(refused)?;
    let meta = file.metadata().map_err(|e| Refused::Io(e.kind()))?;
    if !meta.is_file() {
        return Err(Refused::Skip(Skip::NotAFile));
    }
    if in_the_cloud(&meta) {
        return Err(Refused::Skip(Skip::Offline));
    }
    let len = meta.len();
    if max_size != 0 && len > max_size {
        return Err(Refused::Skip(Skip::TooBig));
    }
    Ok((file, len))
}

/// Open a regular local file without blocking, following links, touching read
/// times, or recalling offline cloud placeholders.
pub fn open_local_file(path: &Path, max_size: u64) -> Option<(File, u64)> {
    open(path, max_size, false).ok()
}

fn refused(e: std::io::Error) -> Refused {
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::ELOOP) {
        return Refused::Skip(Skip::NotAFile);
    }
    // What is in the cloud, asked for by a thread nothing is fetched for.
    #[cfg(target_os = "macos")]
    if e.raw_os_error() == Some(libc::EDEADLK) {
        return Refused::Skip(Skip::Offline);
    }
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    #[cfg(windows)]
    if matches!(e.raw_os_error(), Some(32 | 33)) {
        return Refused::Skip(Skip::Locked);
    }
    Refused::Io(e.kind())
}

#[cfg(unix)]
pub(crate) fn open_quietly(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let with = |flags: i32| File::options().read(true).custom_flags(flags).open(path);
    let base = libc::O_NONBLOCK | libc::O_NOFOLLOW;
    // Only a file's owner may leave its read time alone; anybody else asks again.
    #[cfg(target_os = "linux")]
    match with(base | libc::O_NOATIME) {
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {}
        other => return other,
    }
    with(base)
}

/// Shared for reading, writing and deletion — `std`'s default — read front
/// to back, which the cache manager is told, and opened without fetching a
/// cloud file's data, so that its attributes can say it is not here.
#[cfg(windows)]
pub(crate) fn open_quietly(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
    const FILE_FLAG_OPEN_NO_RECALL: u32 = 0x0010_0000;
    File::options()
        .read(true)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL)
        .open(path)
}

/// OneDrive's and other cloud providers' placeholders: offline, or recalled on
/// open or on the first read.
#[cfg(windows)]
pub(crate) fn in_the_cloud(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    recalled(meta.file_attributes())
}

/// Whether Windows file attributes say the data is not on this disk.
#[cfg_attr(not(windows), allow(dead_code))]
fn recalled(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x0004_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

/// iCloud's evicted files are `SF_DATALESS`, and reading one downloads it.
#[cfg(target_os = "macos")]
pub(crate) fn in_the_cloud(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    const SF_DATALESS: u32 = 0x4000_0000;
    meta.st_flags() & SF_DATALESS != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn in_the_cloud(_meta: &std::fs::Metadata) -> bool {
    false
}

/// The same asked of the name, before opening.
#[cfg(target_os = "macos")]
fn in_the_cloud_before(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| in_the_cloud(&m))
}

#[cfg(not(target_os = "macos"))]
fn in_the_cloud_before(_path: &Path) -> bool {
    false
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn open_quietly(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_placeholder_is_told_by_its_attributes() {
        // A OneDrive file kept online only; one pinned to this disk; a plain file.
        assert!(recalled(0x0040_0000 | 0x20));
        assert!(recalled(0x1000));
        assert!(recalled(0x0004_0000));
        assert!(!recalled(0x0008_0000 | 0x20));
        assert!(!recalled(0x80));
    }
}
