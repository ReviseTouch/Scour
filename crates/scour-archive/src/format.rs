//! What an archive is, read from its first bytes. The name decides only for
//! a plain tar too old to carry tar's mark.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// What a tar, or a single file, is packed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Plain,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZip,
    Rar,
    Tar(Packing),
    /// One file packed on its own: `notes.txt.gz`.
    Single(Packing),
}

/// The archive `path` is, or `None` when it is none this crate knows.
pub fn format_of(path: &Path) -> io::Result<Option<Format>> {
    if !std::fs::metadata(path)?.is_file() {
        return Ok(None);
    }
    let mut file = File::open(path)?;
    let mut head = [0u8; 8];
    let n = read_up_to(&mut file, &mut head)?;
    let head = &head[..n];
    Ok(
        if head.starts_with(b"PK\x03\x04")
            || head.starts_with(b"PK\x05\x06")
            || head.starts_with(b"PK\x07\x08")
        {
            Some(Format::Zip)
        } else if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
            Some(Format::SevenZip)
        } else if head.starts_with(b"Rar!\x1A\x07") {
            Some(Format::Rar)
        } else if let Some(packing) = packing_of(head) {
            Some(if holds_tar(path, packing) {
                Format::Tar(packing)
            } else {
                Format::Single(packing)
            })
        } else if holds_tar(path, Packing::Plain) || named(path, "tar") {
            Some(Format::Tar(Packing::Plain))
        } else if has_zip_eocd(&mut file) {
            Some(Format::Zip)
        } else {
            None
        },
    )
}

/// Preamble-wrapped ZIPs (`.crx`, self-extracting stubs) keep EOCD near EOF.
fn has_zip_eocd(file: &mut File) -> bool {
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if len < 22 {
        return false;
    }
    let look = len.min(65_557);
    if file.seek(SeekFrom::End(-(look as i64))).is_err() {
        return false;
    }
    let mut tail = vec![0u8; look as usize];
    if read_up_to(file, &mut tail).ok() != Some(tail.len()) {
        return false;
    }
    (0..=tail.len().saturating_sub(22))
        .rev()
        .any(|i| &tail[i..i + 4] == b"PK\x05\x06")
}

fn packing_of(head: &[u8]) -> Option<Packing> {
    if head.starts_with(b"\x1F\x8B") {
        Some(Packing::Gzip)
    } else if head.starts_with(b"BZh") {
        Some(Packing::Bzip2)
    } else if head.starts_with(b"\xFD7zXZ\x00") {
        Some(Packing::Xz)
    } else if head.starts_with(b"\x28\xB5\x2F\xFD") {
        Some(Packing::Zstd)
    } else {
        None
    }
}

/// Whether the first block, unpacked, carries tar's `ustar` mark.
fn holds_tar(path: &Path, packing: Packing) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(mut reader) = unpacked(file, packing) else {
        return false;
    };
    let mut block = [0u8; 512];
    matches!(read_up_to(&mut reader, &mut block), Ok(512)) && &block[257..262] == b"ustar"
}

pub(crate) fn named(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// A reader of what `packing` packed in `inner`.
pub(crate) fn unpacked<'a>(
    inner: impl Read + 'a,
    packing: Packing,
) -> io::Result<Box<dyn Read + 'a>> {
    let inner = BufReader::new(inner);
    Ok(match packing {
        Packing::Plain => Box::new(inner),
        Packing::Gzip => Box::new(flate2::bufread::MultiGzDecoder::new(inner)),
        Packing::Bzip2 => Box::new(bzip2::bufread::MultiBzDecoder::new(inner)),
        Packing::Xz => Box::new(lzma_rust2::XzReader::new(inner, true)),
        Packing::Zstd => Box::new(structured_zstd::decoding::StreamingDecoder::new(inner)),
    })
}

/// Fills `buf` as far as the reader goes; the count read.
pub(crate) fn read_up_to(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match reader.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}
