//! The words in a Visio drawing (`.vsd`, Visio 5 to 2010). Its one stream is
//! a tree of pieces, most of them packed: each is unpacked and the text in it
//! kept, in the order of the pages.

use std::collections::HashSet;

use super::File;
use crate::build::Builder;
use crate::raw;

const MOST: usize = 64 << 20;
const MOST_PIECES: usize = 50_000;

/// Where a piece lies and how it is kept.
struct Piece {
    at: usize,
    size: usize,
    format: u16,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Piece {
    /// The pointer at `at`; Visio 5's are shorter.
    fn read(b: &[u8], at: usize, old: bool) -> Option<Piece> {
        let (format, at) = if old {
            (u16_at(b, at + 2)?, at + 8)
        } else {
            (u16_at(b, at + 16)?, at + 8)
        };
        Some(Piece {
            at: u32_at(b, at)? as usize,
            size: u32_at(b, at + 4)? as usize,
            format,
        })
    }

    fn unpacked(&self, b: &[u8]) -> Option<Vec<u8>> {
        let bytes = b.get(self.at..self.at.checked_add(self.size)?)?;
        Some(if self.format & 2 != 0 {
            unpack(bytes)
        } else {
            bytes.to_vec()
        })
    }
}

pub(super) fn draw(file: &mut File, out: &mut Builder) {
    let Some(b) = file.stream("VisioDocument", MOST) else {
        return;
    };
    let mut words = Vec::new();
    if let Some(&version) = b.get(0x1a) {
        let old = version < 6;
        if let Some(root) = Piece::read(&b, 0x24, old) {
            let mut seen = HashSet::new();
            walk(&b, &root, old, 0, &mut seen, &mut words);
        }
    }
    let mut once = HashSet::new();
    words.retain(|w: &String| once.insert(w.clone()));
    raw::words_in(&words, out);
}

/// The text in a piece and in those it points at.
fn walk(
    b: &[u8],
    p: &Piece,
    old: bool,
    deep: usize,
    seen: &mut HashSet<usize>,
    words: &mut Vec<String>,
) {
    if deep > 8 || seen.len() > MOST_PIECES || !seen.insert(p.at) {
        return;
    }
    let Some(data) = p.unpacked(b) else { return };
    // An unpacked piece starts with four bytes the plain ones do not have.
    let shift = if p.format & 2 != 0 { 4 } else { 0 };
    match p.format >> 4 {
        // Pages, shapes, styles: chunks, with the words in them.
        0x8 | 0xc | 0xd => words.extend(texts(&data[shift.min(data.len())..], old)),
        0x5 | 0 | 4 => {
            for child in children(&data, shift, old).unwrap_or_default() {
                walk(b, &child, old, deep + 1, seen, words);
            }
        }
        _ => {}
    }
}

/// The pointers a piece holds: how many, and where they start, at an offset
/// its first word gives.
fn children(data: &[u8], shift: usize, old: bool) -> Option<Vec<Piece>> {
    let at = (u32_at(data, shift)? as usize)
        .checked_add(shift)?
        .checked_sub(4)?;
    let (count, first, width) = if old {
        (
            usize::from(u16_at(data, at.checked_add(2)?)?),
            at.checked_add(6)?,
            16,
        )
    } else {
        (
            u32_at(data, at.checked_add(4)?)? as usize,
            at.checked_add(12)?,
            18,
        )
    };
    Some(
        (0..count.min(MOST_PIECES))
            .map_while(|n| Piece::read(data, first + n * width, old))
            .filter(|p| p.size > 0)
            .collect(),
    )
}

/// The runs of text in a page's chunks: a text chunk's eight bytes of its
/// own, then the words to a NUL.
fn texts(data: &[u8], old: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 16 <= data.len() && out.len() < 10_000 {
        let kind = u32_at(data, at).unwrap_or(0);
        let size = u32_at(data, at + 12).unwrap_or(0) as usize;
        // A text's chunk, by its number and a length that fits.
        let head = if old { 12 } else { 19 };
        if kind != 0x0e || size < 10 || at + head + size > data.len() {
            at += 1;
            continue;
        }
        let text = &data[at + head + 8..at + head + size];
        let words = if text.get(1) == Some(&0) || text.len() > 3 && text[3] == 0 {
            let units = text
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| u16::from_le_bytes(*x));
            String::from_utf16_lossy(&units.take_while(|&u| u != 0).collect::<Vec<_>>())
        } else {
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            scour_extract::cp1254_decode(&text[..end])
        };
        // Where a field's value was put, a mark stands in the text.
        let words = words.replace('\u{fffc}', "");
        let words = words.trim();
        let alone = words.chars().count() == 1 && !words.is_ascii();
        if words.chars().any(char::is_alphanumeric) && !words.contains('\u{fffd}') && !alone {
            out.push(words.replace(['\r', '\u{b}'], "\n"));
        }
        at += head + size;
    }
    out
}

/// Visio's packing: a byte of flags, then for each a byte as it is or a place
/// in the last 4096 and a length of 3 to 18.
fn unpack(b: &[u8]) -> Vec<u8> {
    // The bytes before the first are zeros: the window starts empty, written
    // from its 18th place on.
    const START: usize = 4096;
    let mut out = vec![0u8; START];
    let mut bytes = b.iter().copied();
    'all: while let Some(flags) = bytes.next() {
        for bit in 0..8 {
            if flags >> bit & 1 == 1 {
                let Some(c) = bytes.next() else { break 'all };
                out.push(c);
                continue;
            }
            let (Some(low), Some(high)) = (bytes.next(), bytes.next()) else {
                break 'all;
            };
            let place = (usize::from(high & 0xf0) << 4 | usize::from(low)) + 18;
            // How far back that place was last written.
            let back = (out.len() - START).wrapping_sub(place) & 4095;
            let back = if back == 0 { 4096 } else { back };
            for _ in 0..usize::from(high & 0x0f) + 3 {
                out.push(out[out.len() - back]);
            }
        }
        if out.len() > MOST {
            break;
        }
    }
    out.split_off(START)
}
