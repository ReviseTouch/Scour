//! What an archive holds, as a sheet: each entry's path, its size and when it
//! was changed, in the order the archive keeps them. A zip by its central
//! directory, read from its end whatever its size; a tar, plain or packed
//! with gzip, xz, zstd or lzip, header by header from its start, its contents
//! passed over. Nothing in it is unpacked to disk, and no entry is opened.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use scour_flow::{Align, Block, Flow, GridCell, GridRow, Sheet};

/// Rows listed at most.
const MOST_ROWS: usize = scour_flow::MOST_SHEET_ROWS;
/// Entries listed at most when an archive is opened as a folder.
pub const MOST_ENTRIES: usize = 20_000;
/// Bytes of a packed tar unpacked at most, to reach its headers.
const MOST_UNPACKED: u64 = 256 << 20;

/// Whether `path` is an archive listed here: the format table's `zip` and
/// `tar` readers (`scour_formats`).
pub fn lists(path: &Path) -> bool {
    format_of(path).is_some_and(|f| {
        f.flows
            && matches!(
                f.like,
                "zip"
                    | "tar"
                    | "rar"
                    | "7z"
                    | "sqlite"
                    | "dbf"
                    | "mdb"
                    | "npy"
                    | "npz"
                    | "mbox"
                    | "img"
                    | "deb"
                    | "rpm"
                    | "cab"
                    | "iso"
            )
    }) && scour_formats::gzipped(path).is_none()
}

/// The format table's row for `path`: a tar's for one packed whole by what
/// lists it by its bytes alone, `a.tar.zst`; else its extension's.
pub fn format_of(path: &Path) -> Option<&'static scour_formats::Format> {
    scour_formats::packed_tar(path).or_else(|| scour_formats::of_path(path))
}

/// A dBase table's sheet: its header and the records a sheet shows, read.
fn dbase(file: File, head: &[u8; 32]) -> Result<Flow, String> {
    let header = u64::from(u16::from_le_bytes([head[8], head[9]]));
    let record = u64::from(u16::from_le_bytes([head[10], head[11]]));
    let want = header + record * (MOST_ROWS as u64 + 1);
    let mut bytes = head.to_vec();
    file.take(want.saturating_sub(32))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    crate::dbase(&bytes, "dBase")
}

/// A file gzipped whole, unpacked: up to `most` bytes of it, or refused.
pub fn gunzip(packed: &[u8], most: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(packed)
        .take(most + 1)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() as u64 > most {
        return Err("too large to draw unpacked".into());
    }
    Ok(out)
}

/// What the file at `path` holds, by what its name says it is: an array, a
/// mailbox, a disk image or a package read by its own reader, anything else
/// listed as an archive by its bytes.
fn open_regular(path: &Path) -> Result<File, String> {
    let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !md.is_file() {
        return Err("not a regular file".into());
    }
    File::open(path).map_err(|e| e.to_string())
}

pub fn listing_of(path: &Path) -> Result<Flow, String> {
    read_as(format_of(path).map(|f| f.like), open_regular(path)?)
}

/// The same for a file whose name says nothing of it, by its first bytes: a
/// browser's `History`, a package renamed. None for one listed by no reader.
pub fn listing_by_bytes(path: &Path) -> Option<Result<Flow, String>> {
    let mut file = open_regular(path).ok()?;
    let mut head = [0u8; 512];
    let got = file.read(&mut head).ok()?;
    let kind = kind_of(&head[..got])?;
    std::io::Seek::rewind(&mut file).ok()?;
    Some(read_as(Some(kind), file))
}

/// The first bytes of what is read here whatever it is called.
const KINDS: &[(&[u8], &str)] = &[
    (b"SQLite format 3\0", "sqlite"),
    (b"\0\x01\0\0Standard ", "mdb"),
    (b"Rar!\x1a\x07", "rar"),
    (b"7z\xbc\xaf\x27\x1c", "7z"),
    (b"\x93NUMPY", "npy"),
    (b"!<arch>\ndebian", "deb"),
    (&[0xed, 0xab, 0xee, 0xdb], "rpm"),
    (b"MSCF\0\0\0\0", "cab"),
    (b"QFI\xfb", "img"),
    (b"KDMV", "img"),
];

fn kind_of(head: &[u8]) -> Option<&'static str> {
    if head.get(257..262) == Some(b"ustar") {
        return Some("tar");
    }
    let (_, kind) = KINDS.iter().find(|(start, _)| head.starts_with(start))?;
    Some(kind)
}

/// `file` read by the reader of `kind`; without one, as an archive.
fn read_as(kind: Option<&str>, mut file: File) -> Result<Flow, String> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    match kind {
        Some("mdb") => crate::access::database(file),
        Some("npy") => crate::array::npy(&file, len),
        Some("npz") => crate::array::npz(&mut file, len),
        Some("mbox") => crate::mailbox::mbox(file),
        Some("img") => crate::disk::disk(&file, len),
        Some("deb") => crate::package::deb(&file, len),
        Some("rpm") => crate::package::rpm(&file, len),
        Some("cab") => crate::package::cab(&file, len),
        Some("iso") => crate::package::iso(&file, len),
        _ => listing(file),
    }
}

/// Whether the file at `path` opens as a folder: a zip by its bytes — a
/// document, a book, an application's package, whatever its name — or an
/// archive the table says is listed here.
pub fn opens(path: &Path) -> bool {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = [0u8; 4];
    let zipped = File::open(path).is_ok_and(|mut f| {
        f.read_exact(&mut head).is_ok()
            && matches!(
                &head,
                b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08" | b"Cr24"
            )
    });
    zipped
        || format_of(path).is_some_and(|f| {
            f.flows
                && matches!(
                    f.like,
                    "zip" | "tar" | "rar" | "7z" | "deb" | "rpm" | "cab" | "iso"
                )
        }) && scour_formats::gzipped(path).is_none()
}

/// What the archive at `path` holds, opened as a folder: one sheet of every
/// entry's path, size and date, up to [`MOST_ENTRIES`] — not a preview's
/// share. A zip by its bytes whatever its name; a package or a disc, its
/// files without its facts.
pub fn entries_of(path: &Path) -> Result<Flow, String> {
    let mut file = open_regular(path)?;
    let mut head = [0u8; 4];
    let zipped =
        file.read_exact(&mut head).is_ok() && (head.starts_with(b"PK") || &head == b"Cr24");
    use std::io::Seek;
    file.rewind().map_err(|e| e.to_string())?;
    let flow = match format_of(path).map(|f| f.like) {
        _ if zipped => archive(file, MOST_ENTRIES)?,
        Some("zip" | "tar" | "rar" | "7z") => archive(file, MOST_ENTRIES)?,
        Some("deb" | "rpm" | "cab" | "iso") => listing_of(path)?,
        _ => return Err("not an archive".into()),
    };
    // The files' sheet, the last: a package's facts stand before it.
    let files = flow.blocks.into_iter().rev().find_map(|b| match b {
        Block::Sheet(s) if s.rows.first().is_some_and(|r| r.cells.len() == 3) => Some(s),
        _ => None,
    });
    Ok(Flow {
        blocks: vec![Block::Sheet(files.ok_or("no files in it")?)],
        cut: false,
    })
}

/// The listing of the archive opened as `file`.
pub fn listing(mut file: File) -> Result<Flow, String> {
    let mut head = [0u8; 32];
    let got = file.read(&mut head).map_err(|e| e.to_string())?;
    if crate::is_dbase(&head[..got]) {
        return dbase(file, &head);
    }
    if head[..got].starts_with(b"SQLite f") {
        use std::io::Seek;
        file.rewind().map_err(|e| e.to_string())?;
        return crate::sqlite::database(file);
    }
    use std::io::Seek;
    file.rewind().map_err(|e| e.to_string())?;
    archive(file, MOST_ROWS).map(Flow::bounded)
}

/// An archive's entries, `most` of them at most, as one sheet: a zip, a RAR,
/// a 7z or a tar by its first bytes.
fn archive(mut file: File, most: usize) -> Result<Flow, String> {
    let mut head = [0u8; 32];
    let got = file.read(&mut head).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut rows = Vec::new();
    let cut = if head[..got].starts_with(b"PK") || head[..got].starts_with(b"Cr24") {
        zip(&mut file, len, &mut rows, most)?
    } else if head[..got].starts_with(b"Rar!\x1a\x07") {
        rar(&mut file, len, head.get(6) == Some(&1), &mut rows, most)?
    } else if head[..got].starts_with(b"7z\xbc\xaf\x27\x1c") {
        sevenz(&mut file, &mut rows, most)?
    } else {
        use std::io::Seek;
        file.rewind().map_err(|e| e.to_string())?;
        let mut info = None;
        let cut = tar(unpacked(BufReader::new(file))?, &mut rows, &mut info, most)?;
        // A package of Arch's or Alpine's says what it is in its first entry.
        if let Some(info) = info {
            let facts = crate::package::pkginfo(&String::from_utf8_lossy(&info));
            return Ok(Flow {
                blocks: vec![
                    Block::Sheet(facts_sheet("Package", facts)),
                    Block::Sheet(entries("Files".into(), rows, cut)),
                ],
                cut: false,
            });
        }
        cut
    };
    Ok(Flow {
        blocks: vec![Block::Sheet(entries(String::new(), rows, cut))],
        cut: false,
    })
}

/// A listing's sheet: each entry's name, size and date, under `name`.
pub(crate) fn entries(name: String, rows: Vec<GridRow>, cut: bool) -> Sheet {
    let name_width = width_of(&rows, 0, 12, 60);
    sheet(
        name,
        &["Name", "Size", "Modified"],
        vec![name_width, 7.0, 10.0],
        rows,
        cut,
    )
}

/// `r` unpacked by what its first bytes say packed it — gzip, xz, zstd or
/// lzip — or as it is when nothing did; at most `MOST_UNPACKED` bytes of it.
pub fn unpacked<'a>(mut r: impl BufRead + 'a) -> Result<Box<dyn Read + 'a>, String> {
    let head = r.fill_buf().map_err(|e| e.to_string())?;
    let out: Box<dyn Read + 'a> = if head.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::MultiGzDecoder::new(r))
    } else if head.starts_with(b"\xfd7zXZ\0") {
        Box::new(lzma_rust2::XzReader::new(r, true))
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(structured_zstd::decoding::StreamingDecoder::new(r))
    } else if head.starts_with(b"LZIP") {
        Box::new(lzma_rust2::LzipReader::new(r))
    } else if head.starts_with(b"BZh") {
        Box::new(bzip2::bufread::MultiBzDecoder::new(r))
    } else {
        Box::new(r)
    };
    Ok(Box::new(out.take(MOST_UNPACKED)))
}

/// A sheet whose first row names its columns and stays in view: what a
/// listing draws, and any reader that lists.
pub fn sheet(
    name: String,
    heads: &[&str],
    widths: Vec<f32>,
    rows: Vec<GridRow>,
    cut: bool,
) -> Sheet {
    let mut all = Vec::with_capacity(rows.len() + 1);
    all.push(GridRow {
        cells: heads
            .iter()
            .map(|t| GridCell {
                text: (*t).to_owned(),
                bold: true,
                shade: Some([0xf6, 0xf8, 0xfa]),
                ..GridCell::default()
            })
            .collect(),
    });
    all.extend(rows);
    Sheet {
        name,
        widths,
        rows: all,
        frozen: true,
        cut,
    }
}

/// A sheet of facts: each one's name bold, its value beside it.
pub(crate) fn facts_sheet<K: Into<String>>(
    name: &str,
    facts: impl IntoIterator<Item = (K, String)>,
) -> Sheet {
    let rows: Vec<GridRow> = facts
        .into_iter()
        .map(|(k, v)| GridRow {
            cells: vec![
                GridCell {
                    text: k.into(),
                    bold: true,
                    ..GridCell::default()
                },
                cell(v, false),
            ],
        })
        .collect();
    Sheet {
        name: name.into(),
        widths: vec![width_of(&rows, 0, 8, 24), width_of(&rows, 1, 20, 80)],
        rows,
        frozen: false,
        cut: false,
    }
}

/// A column's width in ems, by the longest text in it, held between `least`
/// and `most` characters.
pub fn width_of(rows: &[GridRow], column: usize, least: usize, most: usize) -> f32 {
    rows.iter()
        .filter_map(|r| r.cells.get(column))
        .map(|c| c.text.chars().count())
        .max()
        .unwrap_or(least)
        .clamp(least, most) as f32
        * 0.55
        + 1.0
}

/// A cell that says `text`, aligned to the right when `right`.
pub fn cell(text: impl Into<String>, right: bool) -> GridCell {
    GridCell {
        text: text.into(),
        align: right.then_some(Align::Right),
        ..GridCell::default()
    }
}

/// One entry as a row: a folder's name bold, a file's size beside it.
pub(crate) fn row(name: &str, size: Option<u64>, when: String, folder: bool) -> GridRow {
    GridRow {
        cells: vec![
            GridCell {
                text: name.to_owned(),
                bold: folder,
                ..GridCell::default()
            },
            GridCell {
                text: size.filter(|_| !folder).map(bytes).unwrap_or_default(),
                align: Some(Align::Right),
                ..GridCell::default()
            },
            GridCell {
                text: when,
                ..GridCell::default()
            },
        ],
    }
}

fn zip(file: &mut File, len: u64, rows: &mut Vec<GridRow>, most: usize) -> Result<bool, String> {
    let mut cd = Vec::new();
    let mut read = 0;
    let mut entries = Vec::new();
    if !crate::zip::load_central(file, len, &mut cd, &mut read, |e| entries.push(e)) {
        return Err("no directory to list".into());
    }
    for e in entries.iter().take(most) {
        let name = String::from_utf8_lossy(e.name_in(&cd));
        let folder = name.ends_with('/');
        // Past four gigabytes the size is in an extra field this does not read.
        let size = (e.uncomp_size != u64::from(u32::MAX)).then_some(e.uncomp_size);
        rows.push(row(&name, size, dos_time(e.modified), folder));
    }
    Ok(entries.len() > most)
}

/// A RAR archive's file headers, read and passed over block by block: RAR5's
/// when `five`, else RAR 1.5–4's. Headers are not packed, so nothing is
/// unpacked; an archive whose headers are encrypted lists nothing.
fn rar(
    file: &mut File,
    len: u64,
    five: bool,
    rows: &mut Vec<GridRow>,
    most: usize,
) -> Result<bool, String> {
    use std::io::{Seek, SeekFrom};
    let mut at: u64 = if five { 8 } else { 7 };
    let mut buf = Vec::new();
    while at < len {
        if rows.len() >= most {
            return Ok(true);
        }
        // A header in the first 8 KB read; one longer — a name runs to 64 KB —
        // read again whole.
        let mut next = None;
        for want in [8_192u64, 70_000] {
            file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
            buf.resize((len - at).min(want) as usize, 0);
            let n = read_up_to(file, &mut buf)?;
            let b = &buf[..n];
            let read = if five {
                rar5_block(b, rows)
            } else {
                rar4_block(b, rows)
            };
            match read {
                Err(e) if e == "cut short" && (n as u64) < len - at => continue,
                other => {
                    next = other?;
                    break;
                }
            }
        }
        match next {
            Some(step) if step > 0 => at += step,
            _ => break,
        }
    }
    if rows.is_empty() {
        return Err("nothing listed".into());
    }
    Ok(false)
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> Result<usize, String> {
    let mut n = 0;
    while n < buf.len() {
        match file.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(n)
}

/// A RAR5 variable-length number, and the bytes it took.
fn vint(b: &[u8]) -> Option<(u64, usize)> {
    let mut n = 0u64;
    for (i, &byte) in b.iter().enumerate().take(10) {
        n |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((n, i + 1));
        }
    }
    None
}

/// One RAR5 block: a file's row if it is one; how far the next block is.
fn rar5_block(b: &[u8], rows: &mut Vec<GridRow>) -> Result<Option<u64>, String> {
    let (size, size_len) = vint(b.get(4..).unwrap_or_default()).ok_or("cut short")?;
    let start = 4 + size_len;
    let head = b.get(start..start + size as usize).ok_or("cut short")?;
    let mut at = 0;
    let next = |at: &mut usize| -> Result<u64, String> {
        let (v, n) = vint(head.get(*at..).unwrap_or_default()).ok_or("cut short")?;
        *at += n;
        Ok(v)
    };
    let kind = next(&mut at)?;
    let flags = next(&mut at)?;
    if flags & 1 != 0 {
        next(&mut at)?;
    }
    let data = if flags & 2 != 0 { next(&mut at)? } else { 0 };
    match kind {
        // Encrypted headers: what the archive holds is not to be read.
        4 => return Err("its names are encrypted".into()),
        5 => return Ok(None),
        2 => {
            let file_flags = next(&mut at)?;
            let size = next(&mut at)?;
            next(&mut at)?; // attributes
            let mtime = if file_flags & 2 != 0 {
                let t = head.get(at..at + 4).ok_or("cut short")?;
                at += 4;
                i64::from(u32::from_le_bytes([t[0], t[1], t[2], t[3]]))
            } else {
                0
            };
            if file_flags & 4 != 0 {
                at += 4;
            }
            next(&mut at)?; // compression
            next(&mut at)?; // host
            let name_len = next(&mut at)? as usize;
            let name = head.get(at..at + name_len).ok_or("cut short")?;
            let name = String::from_utf8_lossy(name);
            let folder = file_flags & 1 != 0;
            rows.push(row(&name, Some(size), unix_time(mtime), folder));
        }
        _ => {}
    }
    Ok(Some((start as u64) + size + data))
}

/// One RAR 1.5–4 block: a file's row if it is one; how far the next block is.
fn rar4_block(b: &[u8], rows: &mut Vec<GridRow>) -> Result<Option<u64>, String> {
    let h = b.get(..7).ok_or("cut short")?;
    let kind = h[2];
    let flags = u16::from_le_bytes([h[3], h[4]]);
    let size = u64::from(u16::from_le_bytes([h[5], h[6]]));
    if size < 7 {
        return Ok(None);
    }
    let add = if flags & 0x8000 != 0 {
        let a = b.get(7..11).ok_or("cut short")?;
        u64::from(u32::from_le_bytes([a[0], a[1], a[2], a[3]]))
    } else {
        0
    };
    match kind {
        // The main header: a flag says its names are encrypted.
        0x73 if flags & 0x80 != 0 => return Err("its names are encrypted".into()),
        0x7b => return Ok(None),
        0x74 => {
            let f = b.get(7..size as usize).ok_or("cut short")?;
            let pack = u64::from(u32::from_le_bytes([f[0], f[1], f[2], f[3]]));
            let mut unpacked = u64::from(u32::from_le_bytes([f[4], f[5], f[6], f[7]]));
            let time = u32::from_le_bytes([f[13], f[14], f[15], f[16]]);
            let name_len = usize::from(u16::from_le_bytes([f[19], f[20]]));
            let mut at = 25;
            let mut high_pack = 0;
            if flags & 0x100 != 0 {
                let hi = f.get(at..at + 8).ok_or("cut short")?;
                high_pack = u64::from(u32::from_le_bytes([hi[0], hi[1], hi[2], hi[3]]));
                unpacked |= u64::from(u32::from_le_bytes([hi[4], hi[5], hi[6], hi[7]])) << 32;
                at += 8;
            }
            let name = f.get(at..at + name_len).ok_or("cut short")?;
            // A Unicode name follows its old-style one after a zero.
            let name = match name.iter().position(|&c| c == 0) {
                Some(z) => &name[..z],
                None => name,
            };
            let name = String::from_utf8(name.to_vec())
                .unwrap_or_else(|_| name.iter().map(|&c| crate::cp1252_char(c)).collect())
                .replace('\\', "/");
            let folder = flags & 0xe0 == 0xe0;
            rows.push(row(&name, Some(unpacked), dos_time(time), folder));
            return Ok(Some(size + (pack | (high_pack << 32))));
        }
        _ => {}
    }
    Ok(Some(size + add))
}

/// A 7z archive's entries, from its header: packed with LZMA as a rule, so
/// read with `sevenz-rust2`, the header alone and within 64 MB. An archive
/// whose names are encrypted lists nothing.
fn sevenz(file: &mut File, rows: &mut Vec<GridRow>, most: usize) -> Result<bool, String> {
    let archive = sevenz_rust2::Archive::read_with_memory_limit(
        file,
        &sevenz_rust2::Password::from_raw(&[]),
        64 << 10,
    )
    .map_err(|e| e.to_string())?;
    for e in archive.files.iter().take(most) {
        let when = if e.has_last_modified_date {
            let ticks = u64::from(e.last_modified_date);
            (ticks / 10_000_000)
                .checked_sub(11_644_473_600)
                .map_or_else(String::new, |s| unix_time(s as i64))
        } else {
            String::new()
        };
        rows.push(row(&e.name, Some(e.size), when, e.is_directory));
    }
    Ok(archive.files.len() > most)
}

/// A DOS date and time, as `2026-11-28 13:04`; empty when unset.
pub(crate) fn dos_time(v: u32) -> String {
    let (date, time) = (v >> 16, v & 0xffff);
    if date == 0 {
        return String::new();
    }
    format!(
        "{}-{:02}-{:02} {:02}:{:02}",
        1980 + (date >> 9),
        (date >> 5) & 0xf,
        date & 0x1f,
        time >> 11,
        (time >> 5) & 0x3f
    )
}

/// A tar's headers, read in order; each entry's contents read past but a
/// package's `.PKGINFO`, kept in `info`. Cut when it holds more than a sheet
/// shows or its bytes end early.
fn tar(
    r: impl Read,
    rows: &mut Vec<GridRow>,
    info: &mut Option<Vec<u8>>,
    most: usize,
) -> Result<bool, String> {
    let mut full = false;
    let (seen, whole) = tar_walk(r, |e, body| {
        if rows.len() >= most {
            full = true;
            return false;
        }
        if e.name == ".PKGINFO" && info.is_none() {
            let mut text = Vec::new();
            let _ = body.take(64 << 10).read_to_end(&mut text);
            *info = Some(text);
        }
        rows.push(row(&e.name, Some(e.size), unix_time(e.mtime), e.folder));
        true
    });
    if seen == 0 {
        return Err("nothing here to list".into());
    }
    Ok(full || !whole)
}

/// One tar entry, as its header and any long name before it say.
pub(crate) struct TarEntry {
    pub name: String,
    pub size: u64,
    pub mtime: i64,
    pub folder: bool,
}

/// A tar's entries in order, each handed to `each` with its contents to read
/// as far as it likes; `each` says false to stop. How many were handed, and
/// whether the tar was read to its end.
pub(crate) fn tar_walk(
    mut r: impl Read,
    mut each: impl FnMut(&TarEntry, &mut dyn Read) -> bool,
) -> (usize, bool) {
    let mut header = [0u8; 512];
    let mut long_name: Option<String> = None;
    let mut seen = 0;
    loop {
        if r.read_exact(&mut header).is_err() {
            return (seen, false);
        }
        if header.iter().all(|&b| b == 0) {
            return (seen, true);
        }
        if !checksum_holds(&header) {
            return (seen, false);
        }
        let size = number(&header[124..136]);
        let kind = header[156];
        let padded = size.div_ceil(512) * 512;
        // A long name, GNU's or POSIX's, is an entry of its own before the one it names.
        if matches!(kind, b'L' | b'x') && size <= 64 << 10 {
            let mut data = vec![0u8; padded as usize];
            if r.read_exact(&mut data).is_err() {
                return (seen, false);
            }
            let data = &data[..size as usize];
            long_name = if kind == b'L' {
                Some(cstr(data))
            } else {
                pax_path(data)
            };
            continue;
        }
        if kind == b'g' || kind == b'x' || kind == b'L' || kind == b'K' {
            if skip(&mut r, padded).is_err() {
                return (seen, false);
            }
            continue;
        }
        let name = long_name.take().unwrap_or_else(|| {
            let name = cstr(&header[0..100]);
            let prefix = if &header[257..262] == b"ustar" {
                cstr(&header[345..500])
            } else {
                String::new()
            };
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            }
        });
        let entry = TarEntry {
            folder: kind == b'5' || name.ends_with('/'),
            name,
            size,
            mtime: number(&header[136..148]) as i64,
        };
        seen += 1;
        let mut body = (&mut r).take(size);
        let go = each(&entry, &mut body);
        let left = body.limit() + (padded - size);
        if !go {
            return (seen, false);
        }
        if skip(&mut r, left).is_err() {
            return (seen, false);
        }
    }
}

fn skip(r: &mut impl Read, n: u64) -> Result<(), String> {
    let copied = std::io::copy(&mut r.take(n), &mut std::io::sink()).map_err(|e| e.to_string())?;
    if copied < n {
        return Err("cut short".into());
    }
    Ok(())
}

/// The header's own sum: what tells a tar from anything else.
fn checksum_holds(h: &[u8; 512]) -> bool {
    let want = number(&h[148..156]);
    let sum: u64 = h
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                u64::from(b)
            }
        })
        .sum();
    want == sum
}

/// An octal field, or GNU's base-256 one for a large number.
fn number(field: &[u8]) -> u64 {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return field[1..]
            .iter()
            .fold(u64::from(field[0] & 0x7f), |n, &b| (n << 8) | u64::from(b));
    }
    field
        .iter()
        .skip_while(|b| **b == b' ')
        .take_while(|b| (b'0'..=b'7').contains(*b))
        .fold(0, |n, &b| n * 8 + u64::from(b - b'0'))
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// A POSIX extended header's `path`, if it gives one.
fn pax_path(data: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(data);
    text.lines().find_map(|line| {
        let (_, record) = line.split_once(' ')?;
        record.strip_prefix("path=").map(str::to_owned)
    })
}

/// Seconds since 1970, as `2026-11-28 13:04` in UTC.
pub fn unix_time(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    written(secs)
}

/// The same for any day, those before 1970 too.
pub(crate) fn written(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// A count with its thousands marked: `12,345`.
pub(crate) fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `dst.len()` bytes of `file` from `offset`, its cursor left alone.
pub(crate) fn read_at(file: &File, offset: u64, dst: &mut [u8]) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt as _;
        file.read_exact_at(dst, offset).is_ok()
    }
    #[cfg(not(unix))]
    {
        use std::io::{Seek, SeekFrom};
        let mut file = file;
        file.seek(SeekFrom::Start(offset)).is_ok() && file.read_exact(dst).is_ok()
    }
}

/// A size as a person reads it: `512 B`, `14 KB`, `3.2 MB`, `1.4 GB`.
pub fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / f64::from(1u32 << 30)),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / f64::from(1u32 << 20)),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} B"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(flow: &Flow) -> Vec<Vec<String>> {
        let Some(Block::Sheet(s)) = flow.blocks.first() else {
            panic!("a sheet");
        };
        s.rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
            .collect()
    }

    fn tar_entry(name: &str, data: &[u8], kind: u8, mtime: u64) -> Vec<u8> {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..108].copy_from_slice(b"0000644\0");
        h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        h[136..148].copy_from_slice(format!("{mtime:011o}\0").as_bytes());
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let mut out = h.to_vec();
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
        out
    }

    #[test]
    fn a_file_gzipped_whole_unpacks_within_its_bound() {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, b".TH LS 1\n").unwrap();
        let packed = enc.finish().unwrap();
        assert_eq!(gunzip(&packed, 64).unwrap(), b".TH LS 1\n");
        assert!(gunzip(&packed, 4).is_err());
        assert!(gunzip(b"not gzip", 64).is_err());
        assert!(!lists(Path::new("ls.1.gz")) && lists(Path::new("a.tar.gz")));
        assert!(lists(Path::new("zstd-1.5.7-2-x86_64.pkg.tar.zst")));
        assert!(!lists(Path::new("ext4.ko.zst")) && !lists(Path::new("ext4.ko.xz")));
    }

    #[test]
    fn a_stream_is_unpacked_by_what_packed_it() {
        // `hello` and a line's end, as `xz` and `zstd` pack it.
        const XZ: &[u8] = &[
            0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x04, 0xe6, 0xd6, 0xb4, 0x46, 0x04, 0xc0,
            0x0a, 0x06, 0x21, 0x01, 0x16, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0xaa, 0x30, 0x8e, 0xa6, 0x01, 0x00, 0x05, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x0a, 0x00,
            0x00, 0x00, 0xa5, 0x60, 0x97, 0xf1, 0x94, 0xf6, 0xfd, 0xe0, 0x00, 0x01, 0x26, 0x06,
            0x3a, 0x93, 0x3b, 0x0a, 0x1f, 0xb6, 0xf3, 0x7d, 0x01, 0x00, 0x00, 0x00, 0x00, 0x04,
            0x59, 0x5a,
        ];
        const ZSTD: &[u8] = &[
            0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x31, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f,
            0x0a, 0x53, 0x88, 0xbd, 0x91,
        ];
        let mut bz = Vec::new();
        bzip2::read::BzEncoder::new(&b"hello\n"[..], bzip2::Compression::fast())
            .read_to_end(&mut bz)
            .unwrap();
        for packed in [XZ, ZSTD, bz.as_slice(), b"hello\n"] {
            let mut out = Vec::new();
            unpacked(packed).unwrap().read_to_end(&mut out).unwrap();
            assert_eq!(out, b"hello\n");
        }
        let mut corrupt_bz = Vec::new();
        assert!(
            unpacked(&b"BZh91AY&SYcorrupt"[..])
                .unwrap()
                .read_to_end(&mut corrupt_bz)
                .is_err()
        );
    }

    #[test]
    fn a_tar_plain_and_gzipped_is_its_entries() {
        let mut tar = tar_entry("dir/", b"", b'5', 1_764_335_040);
        tar.extend(tar_entry("dir/a.txt", b"hello", b'0', 1_764_335_040));
        tar.extend([0u8; 1024]);
        let dir = std::env::temp_dir().join(format!("scour-listing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("a.tar");
        std::fs::write(&plain, &tar).unwrap();
        let gz = dir.join("a.tgz");
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, &tar).unwrap();
        std::fs::write(&gz, enc.finish().unwrap()).unwrap();
        for p in [&plain, &gz] {
            let flow = listing(File::open(p).unwrap()).unwrap();
            assert_eq!(
                texts(&flow),
                [
                    vec!["Name", "Size", "Modified"],
                    vec!["dir/", "", "2025-11-28 13:04"],
                    vec!["dir/a.txt", "5 B", "2025-11-28 13:04"],
                ]
            );
        }
        let _ = std::fs::remove_file(&plain);
        let _ = std::fs::remove_file(&gz);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_zip_is_its_directory_dates_and_all() {
        // One stored file, `a.txt`, written 2026-11-28 13:04.
        let (date, time): (u16, u16) =
            (((2026 - 1980) << 9) | (11 << 5) | 28, (13 << 11) | (4 << 5));
        let mut zip = Vec::new();
        let mut local = b"PK\x03\x04\x14\0\0\0\0\0".to_vec();
        local.extend(time.to_le_bytes());
        local.extend(date.to_le_bytes());
        local.extend([0u8; 4]); // crc, not read
        local.extend(2u32.to_le_bytes());
        local.extend(2u32.to_le_bytes());
        local.extend(5u16.to_le_bytes());
        local.extend(0u16.to_le_bytes());
        local.extend(b"a.txt");
        local.extend(b"hi");
        let cd_at = local.len() as u32;
        zip.extend(&local);
        let mut cd = b"PK\x01\x02\x14\0\x14\0\0\0\0\0".to_vec();
        cd.extend(time.to_le_bytes());
        cd.extend(date.to_le_bytes());
        cd.extend([0u8; 4]);
        cd.extend(2u32.to_le_bytes());
        cd.extend(2u32.to_le_bytes());
        cd.extend(5u16.to_le_bytes());
        cd.extend([0u8; 12]); // extra, comment, disk, attributes
        cd.extend(0u32.to_le_bytes());
        cd.extend(b"a.txt");
        zip.extend(&cd);
        zip.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        zip.extend((cd.len() as u32).to_le_bytes());
        zip.extend(cd_at.to_le_bytes());
        zip.extend(0u16.to_le_bytes());
        let path = std::env::temp_dir().join(format!("scour-listing-{}.zip", std::process::id()));
        std::fs::write(&path, &zip).unwrap();
        let flow = listing(File::open(&path).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(texts(&flow)[1], ["a.txt", "2 B", "2026-11-28 13:04"]);
    }

    /// A stored zip of empty files, by name: the central directory and the
    /// end record, which is all a listing reads.
    fn zip_of(names: &[String]) -> Vec<u8> {
        let mut cd = Vec::new();
        for n in names {
            cd.extend(b"PK\x01\x02\x14\0\x14\0\0\0\0\0");
            cd.extend([0u8; 16]); // time, date, crc, sizes
            cd.extend((n.len() as u16).to_le_bytes());
            cd.extend([0u8; 12]);
            cd.extend(0u32.to_le_bytes());
            cd.extend(n.as_bytes());
        }
        let mut zip = b"PK\x03\x04".to_vec();
        zip.extend([0u8; 26]);
        let at = zip.len() as u32;
        zip.extend(&cd);
        zip.extend(b"PK\x05\x06\0\0\0\0");
        zip.extend((names.len() as u16).to_le_bytes());
        zip.extend((names.len() as u16).to_le_bytes());
        zip.extend((cd.len() as u32).to_le_bytes());
        zip.extend(at.to_le_bytes());
        zip.extend(0u16.to_le_bytes());
        zip
    }

    #[test]
    fn a_zip_under_any_name_opens_whole_as_folders() {
        let names: Vec<String> = (0..2500)
            .map(|i| format!("res/d{}/f{i}.xml", i % 7))
            .collect();
        let dir = std::env::temp_dir().join(format!("scour-opens-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let apk = dir.join("app.apk");
        std::fs::write(&apk, zip_of(&names)).unwrap();
        let text = dir.join("notes.txt");
        std::fs::write(&text, "PK is not a zip").unwrap();
        // The preview's sheet stops at its bound; the folders hold every entry.
        let shown = listing(File::open(&apk).unwrap()).unwrap();
        let whole = entries_of(&apk).unwrap();
        let opens = (opens(&apk), opens(&text));
        let _ = std::fs::remove_file(&apk);
        let _ = std::fs::remove_file(&text);
        let _ = std::fs::remove_dir(&dir);
        assert_eq!(opens, (true, false));
        assert!(texts(&shown).len() <= MOST_ROWS + 1);
        let rows = texts(&whole);
        assert_eq!(rows.len(), names.len() + 1);
        assert!(rows.iter().any(|r| r[0] == "res/d0/f2499.xml"));
        assert!(entries_of(&dir.join("gone.zip")).is_err());
    }

    #[test]
    fn empty_and_preamble_wrapped_zips_open_as_folders() {
        let dir = std::env::temp_dir().join(format!("scour-zip-ext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let empty = dir.join("empty.zip");
        let mut eocd = b"PK\x05\x06".to_vec();
        eocd.extend([0u8; 18]);
        std::fs::write(&empty, &eocd).unwrap();

        let crx = dir.join("ext.crx");
        let mut crx_bytes = b"Cr24\x03\0\0\0\x04\0\0\0meta".to_vec();
        crx_bytes.extend(zip_of(&[
            "manifest.json".to_owned(),
            "popup/index.html".to_owned(),
        ]));
        std::fs::write(&crx, &crx_bytes).unwrap();

        assert!(opens(&empty));
        let empty_rows = texts(&entries_of(&empty).unwrap());
        assert_eq!(empty_rows.len(), 1, "header row only for 0 entries");

        assert!(opens(&crx));
        let crx_rows = texts(&entries_of(&crx).unwrap());
        assert_eq!(crx_rows.len(), 3);
        assert!(crx_rows.iter().any(|r| r[0] == "popup/index.html"));

        let _ = std::fs::remove_file(&empty);
        let _ = std::fs::remove_file(&crx);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_rar5_is_its_file_headers() {
        let mut v = b"Rar!\x1a\x07\x01\x00".to_vec();
        let block = |body: &[u8]| {
            let mut out = vec![0u8; 4]; // crc, not checked
            out.push(body.len() as u8);
            out.extend_from_slice(body);
            out
        };
        v.extend(block(&[1, 0, 0])); // main header
        let mut file = vec![2, 2, 5]; // a file, with 5 bytes of data
        file.extend([2, 11, 0]); // has a time; 11 bytes; attributes
        file.extend(1_764_335_040u32.to_le_bytes());
        file.extend([0, 0, 5]);
        file.extend(b"a.txt");
        v.extend(block(&file));
        v.extend(b"hello");
        v.extend(block(&[5, 0, 0])); // end
        let path = std::env::temp_dir().join(format!("scour-listing-{}.rar", std::process::id()));
        std::fs::write(&path, &v).unwrap();
        let flow = listing(File::open(&path).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(texts(&flow)[1], ["a.txt", "11 B", "2025-11-28 13:04"]);
    }

    #[test]
    fn dates_as_dos_and_unix_write_them() {
        // 2026-11-28 13:04, as DOS packs it.
        let date = ((2026 - 1980) << 9) | (11 << 5) | 28;
        let time = (13 << 11) | (4 << 5);
        assert_eq!(dos_time((date << 16) | time), "2026-11-28 13:04");
        assert_eq!(unix_time(0), "");
        assert_eq!(unix_time(951_782_400), "2000-02-29 00:00");
    }
}
