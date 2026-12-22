//! A camera's raw file, shown by the JPEG the camera wrote beside the
//! sensor's data: every maker keeps one, the shot as the camera saw it, for
//! its own screen. Developing the raw data is a photo editor's work.
//!
//! Where it is: a TIFF-shaped file (most makers, DNG) names it in a
//! directory — `JPEGInterchangeFormat`, a strip compressed as JPEG, a
//! Panasonic `JpgFromRaw` — and Fujifilm's header points at it. For the
//! rest (Canon's CR3, Sigma's, Minolta's, and makers that keep it in their
//! own notes) the file is searched for JPEGs. Of those found, the smallest
//! that still fills the side asked for is decoded: a tile does not decode a
//! 24-megapixel picture. Only a JPEG a decoder reads is a candidate — some
//! makers keep the raw data itself as a lossless JPEG.

use std::fs::File;
use std::path::Path;

use image::{DynamicImage, ImageFormat};
use scour_extract::zip::read_at;

/// The extensions of cameras' raw files.
pub(super) const EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "k25", "kdc", "mef", "mos",
    "mrw", "nef", "nrw", "orf", "pef", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

/// A JPEG the file holds, and the picture it says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    at: u64,
    len: u64,
    width: u32,
    height: u32,
}

/// A raw file's first bytes: a TIFF's (Olympus and Panasonic spell its
/// mark their own way), Fujifilm's, Canon's CR3 and CRW, Sigma's, Minolta's.
pub(super) fn is(head: &[u8]) -> bool {
    let four = head.get(..4).unwrap_or_default();
    matches!(
        four,
        b"II*\0" | b"MM\0*" | b"IIRO" | b"IIRS" | b"MMOR" | b"IIU\0" | b"FOVb" | b"\0MRM"
    ) || head.starts_with(b"FUJIFILMCCD-RAW")
        || (head.get(4..12) == Some(b"ftypcrx "))
        || (head.starts_with(b"II\x1a\0\0\0HEAPCCDR"))
        // A phone's "raw" that is its JPEG under the raw's name.
        || head.starts_with(&[0xff, 0xd8, 0xff])
}

/// The camera's own picture of the shot, turned as the camera was held.
pub(super) fn preview(path: &Path, side: u32) -> Option<DynamicImage> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = [0u8; 96];
    let n = usize::try_from(len.min(96)).ok()?;
    if !read_at(&mut file, 0, &mut head[..n]) || !is(&head[..n]) {
        return None;
    }
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        let bytes = super::read_whole(path)?;
        let img = super::decode(&bytes, Some(ImageFormat::Jpeg))?;
        return Some(super::oriented(img, jpeg_orientation(&bytes)));
    }
    let mut orientation = None;
    let mut spots = Vec::new();
    if head.starts_with(b"FUJIFILMCCD-RAW") {
        let be =
            |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        spots.push((u64::from(be(84)), u64::from(be(88))));
    } else if let Some(mut tiff) = Tiff::open(&mut file, len, 0) {
        let first = tiff.first;
        tiff.walk(first, 0, &mut spots, &mut orientation);
    }
    let mut found: Vec<Found> = spots
        .into_iter()
        .filter(|&(at, n)| n > 0 && at.checked_add(n).is_some_and(|end| end <= len))
        .filter_map(|(at, n)| probe_file(&mut file, at, n))
        .collect();
    let mut whole = None;
    if found.is_empty() {
        // Searched for: the file read whole, once.
        let bytes = super::read_whole(path)?;
        found = search(&bytes);
        whole = Some(bytes);
    }
    let pick = choose(&found, side)?;
    let jpeg = match &whole {
        Some(bytes) => bytes
            .get(pick.at as usize..(pick.at + pick.len) as usize)?
            .to_vec(),
        None => {
            let n = usize::try_from(pick.len).ok().filter(|&n| n <= 64 << 20)?;
            let mut buf = vec![0u8; n];
            read_at(&mut file, pick.at, &mut buf).then_some(buf)?
        }
    };
    let img = super::decode(&jpeg, Some(ImageFormat::Jpeg))?;
    let turn = orientation.unwrap_or_else(|| jpeg_orientation(&jpeg));
    Some(super::oriented(img, turn))
}

/// The smallest that fills `side`, else the largest.
fn choose(found: &[Found], side: u32) -> Option<Found> {
    let longest = |f: &Found| f.width.max(f.height);
    found
        .iter()
        .filter(|f| longest(f) >= side)
        .min_by_key(|f| u64::from(f.width) * u64::from(f.height))
        .or_else(|| {
            found
                .iter()
                .max_by_key(|f| u64::from(f.width) * u64::from(f.height))
        })
        .copied()
}

/// A TIFF's directories, read a few bytes at a time from the file.
struct Tiff<'a> {
    file: &'a mut File,
    len: u64,
    /// Where the TIFF starts in the file: its offsets count from here.
    base: u64,
    le: bool,
    first: u64,
    /// Directories read so far: a loop of them ends here.
    read: usize,
}

const MOST_DIRECTORIES: usize = 64;
const MOST_ENTRIES: usize = 1024;

impl<'a> Tiff<'a> {
    fn open(file: &'a mut File, len: u64, base: u64) -> Option<Tiff<'a>> {
        let mut h = [0u8; 8];
        if !read_at(file, base, &mut h) {
            return None;
        }
        let le = match &h[..2] {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let first = u64::from(if le {
            u32::from_le_bytes([h[4], h[5], h[6], h[7]])
        } else {
            u32::from_be_bytes([h[4], h[5], h[6], h[7]])
        });
        Some(Tiff {
            file,
            len,
            base,
            le,
            first,
            read: 0,
        })
    }

    fn bytes(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        let at = self.base.checked_add(at)?;
        if at.checked_add(n as u64)? > self.len {
            return None;
        }
        let mut buf = vec![0u8; n];
        read_at(self.file, at, &mut buf).then_some(buf)
    }

    fn u16(&self, b: &[u8]) -> u16 {
        let b = [b[0], b[1]];
        if self.le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    }

    fn u32(&self, b: &[u8]) -> u32 {
        let b = [b[0], b[1], b[2], b[3]];
        if self.le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    }

    /// An entry's values as numbers: SHORT, LONG and IFD ones, at most `most`.
    fn numbers(&mut self, entry: &[u8], most: usize) -> Vec<u64> {
        let kind = self.u16(&entry[2..4]);
        let count = self.u32(&entry[4..8]) as usize;
        let size = match kind {
            3 => 2,
            4 | 13 => 4,
            _ => return Vec::new(),
        };
        let count = count.min(most);
        let data = if count * size <= 4 {
            entry[8..12].to_vec()
        } else {
            let at = u64::from(self.u32(&entry[8..12]));
            match self.bytes(at, count * size) {
                Some(b) => b,
                None => return Vec::new(),
            }
        };
        data.chunks_exact(size)
            .take(count)
            .map(|c| {
                if size == 2 {
                    u64::from(self.u16(c))
                } else {
                    u64::from(self.u32(c))
                }
            })
            .collect()
    }

    /// Every JPEG a directory and the ones under it name, as (where, how
    /// long) in the file; and the first directory's orientation.
    fn walk(
        &mut self,
        mut ifd: u64,
        depth: u8,
        spots: &mut Vec<(u64, u64)>,
        orientation: &mut Option<u16>,
    ) {
        while ifd != 0 && self.read < MOST_DIRECTORIES {
            self.read += 1;
            let Some(count) = self.bytes(ifd, 2).map(|b| self.u16(&b) as usize) else {
                return;
            };
            let count = count.min(MOST_ENTRIES);
            let Some(entries) = self.bytes(ifd + 2, count * 12 + 4) else {
                return;
            };
            let (mut jpeg_at, mut jpeg_len) = (None, None);
            let (mut strip_at, mut strip_len, mut compression) = (None, None, None);
            let mut below = Vec::new();
            for e in entries[..count * 12].as_chunks::<12>().0 {
                let tag = self.u16(&e[0..2]);
                match tag {
                    0x0103 => compression = self.numbers(e, 1).first().copied(),
                    0x0111 => strip_at = Some(self.numbers(e, 2)),
                    0x0117 => strip_len = Some(self.numbers(e, 2)),
                    0x0201 => jpeg_at = self.numbers(e, 1).first().copied(),
                    0x0202 => jpeg_len = self.numbers(e, 1).first().copied(),
                    0x0112 if orientation.is_none() && depth == 0 => {
                        *orientation = self.numbers(e, 1).first().map(|&o| o as u16);
                    }
                    0x014a if depth < 3 => below = self.numbers(e, 16),
                    // Panasonic's: the JPEG is the entry's value.
                    0x002e if self.u16(&e[2..4]) == 7 => {
                        let n = u64::from(self.u32(&e[4..8]));
                        let at = u64::from(self.u32(&e[8..12]));
                        spots.push((self.base + at, n));
                    }
                    _ => {}
                }
            }
            if let (Some(at), Some(n)) = (jpeg_at, jpeg_len) {
                spots.push((self.base + at, n));
            }
            if let (Some(at), Some(n), Some(6 | 7 | 99)) = (strip_at, strip_len, compression)
                && at.len() == 1
                && n.len() == 1
            {
                spots.push((self.base + at[0], n[0]));
            }
            for sub in below {
                self.walk(sub, depth + 1, spots, orientation);
            }
            ifd = u64::from(self.u32(&entries[count * 12..count * 12 + 4]));
        }
    }
}

/// What a JPEG in the file is, read from its head.
fn probe_file(file: &mut File, at: u64, len: u64) -> Option<Found> {
    let n = usize::try_from(len.min(512 << 10)).ok()?;
    let mut head = vec![0u8; n];
    if !read_at(file, at, &mut head) {
        return None;
    }
    let (width, height) = decodable(&head)?;
    Some(Found {
        at,
        len,
        width,
        height,
    })
}

/// The size a JPEG says it is, when it is one a picture decoder reads —
/// baseline or progressive, not lossless; None for anything else.
fn decodable(jpeg: &[u8]) -> Option<(u32, u32)> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xff {
            return None;
        }
        let marker = jpeg[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            i += 2;
            continue;
        }
        let seg = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        if seg < 2 || marker == 0xda || marker == 0xd9 {
            return None;
        }
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let sof = jpeg.get(i + 4..i + 9)?;
            let h = u32::from(u16::from_be_bytes([sof[1], sof[2]]));
            let w = u32::from(u16::from_be_bytes([sof[3], sof[4]]));
            return (matches!(marker, 0xc0..=0xc2) && w > 0 && h > 0).then_some((w, h));
        }
        i += 2 + seg;
    }
    None
}

/// Every decodable JPEG in a file read whole, each taken to the file's end:
/// a decoder stops at its own.
fn search(bytes: &[u8]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut from = 0;
    let finder = memchr::memmem::Finder::new(&[0xff, 0xd8, 0xff]);
    for at in finder.find_iter(bytes) {
        if at < from {
            continue;
        }
        if out.len() >= 64 {
            break;
        }
        if let Some((width, height)) = decodable(&bytes[at..bytes.len().min(at + (512 << 10))]) {
            out.push(Found {
                at: at as u64,
                len: (bytes.len() - at) as u64,
                width,
                height,
            });
            from = at + 3;
        }
    }
    out
}

/// The orientation a JPEG's EXIF gives, 1 when it gives none.
pub(super) fn jpeg_orientation(jpeg: &[u8]) -> u16 {
    let mut i = 2;
    while i + 4 <= jpeg.len() && jpeg[i] == 0xff {
        let marker = jpeg[i + 1];
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        let seg = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        let Some(body) = jpeg.get(i + 4..i + 2 + seg) else {
            break;
        };
        if marker == 0xe1 && body.starts_with(b"Exif\0\0") {
            return tiff_orientation(&body[6..]).unwrap_or(1);
        }
        i += 2 + seg;
    }
    1
}

fn tiff_orientation(t: &[u8]) -> Option<u16> {
    let le = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let b = [*t.get(at)?, *t.get(at + 1)?];
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| {
        let b = [
            *t.get(at)?,
            *t.get(at + 1)?,
            *t.get(at + 2)?,
            *t.get(at + 3)?,
        ];
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let count = usize::from(u16_at(ifd)?);
    (0..count.min(MOST_ENTRIES)).find_map(|k| {
        let e = ifd + 2 + k * 12;
        (u16_at(e)? == 0x0112).then(|| u16_at(e + 8))?
    })
}

#[cfg(test)]
pub(super) fn decodable_for_tests(jpeg: &[u8]) -> Option<(u32, u32)> {
    decodable(jpeg)
}
