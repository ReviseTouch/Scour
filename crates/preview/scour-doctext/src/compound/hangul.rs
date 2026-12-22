//! A Hangul document (`.hwp`, version 5): the words of its sections.

use std::io::Read as _;

use super::File;
use crate::build::Builder;
use crate::facts::said;

const MOST: usize = 16 << 20;
const MOST_PARAGRAPHS: usize = 2_000;
/// The record that holds a paragraph's words.
const WORDS: u32 = 67;

pub(super) fn is(file: &mut File) -> bool {
    file.stream("FileHeader", 32)
        .is_some_and(|h| h.starts_with(b"HWP Document File"))
}

pub(super) fn draw(file: &mut File, out: &mut Builder) {
    let flags = file
        .stream("FileHeader", 40)
        .and_then(|h| h.get(36).copied())
        .unwrap_or(0);
    if flags & 2 != 0 {
        out.say_caption(&said("It is locked with a password."));
        return;
    }
    let mut left = MOST_PARAGRAPHS;
    for n in 0..256 {
        let Some(packed) = file.stream(&format!("Section{n}"), MOST) else {
            break;
        };
        let mut section = Vec::new();
        if flags & 1 != 0 {
            // What was unpacked before a break is still words.
            let _ = flate2::read::DeflateDecoder::new(&packed[..])
                .take(MOST as u64)
                .read_to_end(&mut section);
        } else {
            section = packed;
        }
        paragraphs(&section, &mut left, out);
    }
}

/// Each record: ten bits of kind, ten of depth, twelve of size.
fn paragraphs(mut b: &[u8], left: &mut usize, out: &mut Builder) {
    while let Some((head, rest)) = b.split_first_chunk::<4>() {
        let head = u32::from_le_bytes(*head);
        let (size, rest) = match head >> 20 {
            0xfff => match rest.split_first_chunk::<4>() {
                Some((n, rest)) => (u32::from_le_bytes(*n) as usize, rest),
                None => return,
            },
            n => (n as usize, rest),
        };
        let Some((data, rest)) = rest.split_at_checked(size) else {
            return;
        };
        b = rest;
        if head & 0x3ff == WORDS && *left > 0 {
            out.words(&words(data), false);
            out.flush();
            *left -= 1;
        }
    }
}

/// UTF-16, where a number below 32 is a mark: most of them eight units long.
fn words(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| u16::from_le_bytes(*x))
        .collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while let Some(&u) = units.get(at) {
        at += match u {
            0 | 13 | 24..=31 => 1,
            10 => {
                kept.push(u);
                1
            }
            1..=31 => {
                if u == 9 {
                    kept.push(u);
                }
                8
            }
            _ => {
                kept.push(u);
                1
            }
        };
    }
    String::from_utf16_lossy(&kept)
}
