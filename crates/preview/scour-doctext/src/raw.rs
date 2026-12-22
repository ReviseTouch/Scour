//! A file no reader here knows, by what can be seen in it: the pictures it
//! carries, the text in it that reads as words, and its first bytes.

use std::collections::HashSet;

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::said;

/// Pictures shown at most, and the shortest side of one worth showing.
const MOST_SEEN: usize = 12;
const SMALLEST: u32 = 24;
/// Lines of text shown at most, and the longest a line is shown.
const MOST_LINES: usize = 200;
const LONGEST: usize = 200;
/// Bytes shown as bytes, eight a line: what a narrow panel holds.
const BYTES: usize = 256;
const A_LINE: usize = 8;

pub(crate) fn flow(b: &Ends) -> Flow {
    let mut out = Builder::default();
    rest(b, &mut out);
    out.finish()
}

/// What can be seen in `b`, under what a reader has already said of it.
pub(crate) fn rest(b: &Ends, out: &mut Builder) {
    within(b, out);
    first(b, out);
}

/// The pictures and the words in `b`.
pub(crate) fn within(b: &Ends, out: &mut Builder) {
    let pictures = pictures(b);
    if !pictures.is_empty() {
        out.part("Pictures in it");
        for (data, w, h) in pictures {
            out.picture(data, Some(fitted(w, h)));
        }
    }
    let words = words(b);
    if !words.is_empty() || b.len() > 512 {
        words_in(&words, out);
    }
}

/// Lines of text found in a file, or that there are none.
pub(crate) fn words_in(words: &[String], out: &mut Builder) {
    if words.is_empty() {
        out.say_caption(&said("There is no readable text in it."));
        return;
    }
    out.part("Text in it");
    out.code_block(&words.join("\n"));
}

/// Its first bytes, as they are.
pub(crate) fn first(b: &Ends, out: &mut Builder) {
    out.part("Its first bytes");
    out.code_block(&bytes(b.head()));
}

/// Bytes as they are kept: where, their values, the characters among them.
fn bytes(b: &[u8]) -> String {
    let mut out = String::new();
    for (n, line) in b[..b.len().min(BYTES)].chunks(A_LINE).enumerate() {
        let hex: Vec<String> = line.iter().map(|x| format!("{x:02x}")).collect();
        let shown: String = line
            .iter()
            .map(|&x| {
                if (0x20..0x7f).contains(&x) {
                    char::from(x)
                } else {
                    '·'
                }
            })
            .collect();
        out.push_str(&format!(
            "{:04x}  {:<width$}  {shown}\n",
            n * A_LINE,
            hex.join(" "),
            width = A_LINE * 3 - 1
        ));
    }
    out
}

/// The size a picture is given, in ems: its own, held to the panel's.
pub(crate) fn fitted(w: u32, h: u32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32 / 16.0, h.max(1) as f32 / 16.0);
    let shrink = (24.0 / w).min(20.0 / h).min(1.0);
    (w * shrink, h * shrink)
}

/// The PNG and JPEG pictures standing whole in the file, each once.
fn pictures<'a>(b: &Ends<'a>) -> Vec<(&'a [u8], u32, u32)> {
    let mut out: Vec<(&[u8], u32, u32)> = Vec::new();
    let mut seen = HashSet::new();
    for part in [b.head(), b.last()] {
        let mut at = 0;
        while out.len() < MOST_SEEN
            && let Some(found) = memchr::memchr2(0x89, 0xff, &part[at..])
        {
            let start = at + found;
            let here = &part[start..];
            let Some((len, w, h)) = png_of(here).or_else(|| jpeg_of(here)) else {
                at = start + 1;
                continue;
            };
            at = start + len;
            let key = (len, here[..len.min(256)].to_vec());
            if w.min(h) >= SMALLEST && seen.insert(key) {
                out.push((&here[..len], w, h));
            }
        }
    }
    out
}

/// A PNG's length and its sides, its chunks walked to the last.
pub(crate) fn png_of(b: &[u8]) -> Option<(usize, u32, u32)> {
    if !b.starts_with(b"\x89PNG\r\n\x1a\n") || b.get(12..16)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let (w, h) = (side(16)?, side(20)?);
    let mut at = 8usize;
    loop {
        let len = side(at)? as usize;
        let kind = b.get(at + 4..at + 8)?;
        at = at.checked_add(len)?.checked_add(12)?;
        if at > b.len() {
            return None;
        }
        if kind == b"IEND" {
            return Some((at, w, h));
        }
    }
}

/// A JPEG's length and its sides, its segments walked to its end mark.
pub(crate) fn jpeg_of(b: &[u8]) -> Option<(usize, u32, u32)> {
    if !b.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut at = 2;
    let mut sides = None;
    loop {
        if *b.get(at)? != 0xff {
            return None;
        }
        let kind = *b.get(at + 1)?;
        match kind {
            0xff => at += 1,
            0xd9 => return sides.map(|(w, h)| (at + 2, w, h)),
            0x01 | 0xd0..=0xd7 => at += 2,
            0x00 | 0x02..=0xbf => return None,
            _ => {
                let len = usize::from(u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]));
                if len < 2 {
                    return None;
                }
                if matches!(kind, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                    let s = b.get(at + 5..at + 9)?;
                    sides = Some((
                        u32::from(u16::from_be_bytes([s[2], s[3]])),
                        u32::from(u16::from_be_bytes([s[0], s[1]])),
                    ));
                }
                at += 2 + len;
                if kind == 0xda {
                    // The picture itself: up to the next mark that is one.
                    loop {
                        at += memchr::memchr(0xff, b.get(at..)?)?;
                        match b.get(at + 1)? {
                            0x00 | 0xd0..=0xd7 => at += 2,
                            0xff => at += 1,
                            _ => break,
                        }
                    }
                }
            }
        }
    }
}

/// The file's text that reads as words, each line once, in its order.
fn words(b: &Ends) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for part in [b.head(), b.last()] {
        for chunk in part.chunks(CHUNK) {
            if out.len() >= MOST_LINES {
                return out;
            }
            let packed = is_packed(chunk);
            let found = scour_extract::strings(chunk, CHUNK * 2).unwrap_or_default();
            for line in found.lines().map(str::trim).filter(|l| reads(l)) {
                if packed && (line.len() < LONG_BY_CHANCE || !line.is_ascii()) {
                    continue;
                }
                let line = shortened(line);
                if out.len() < MOST_LINES && seen.insert(line.clone()) {
                    out.push(line);
                }
            }
        }
    }
    out
}

/// How much of the file is looked through for text at a time.
const CHUNK: usize = 64 << 10;
/// Bytes at random do not make a run of letters this long.
const LONG_BY_CHANCE: usize = 14;

/// Whether `b` is packed or locked: every byte about as often as any other,
/// so what reads as a word in it is chance.
fn is_packed(b: &[u8]) -> bool {
    if b.len() < 1024 {
        return false;
    }
    let mut counts = [0u32; 256];
    for &x in b {
        counts[usize::from(x)] += 1;
    }
    let len = b.len() as f32;
    let bits: f32 = counts
        .iter()
        .filter(|&&n| n > 0)
        .map(|&n| {
            let p = n as f32 / len;
            -p * p.log2()
        })
        .sum();
    bits > 7.5
}

pub(crate) fn shortened(line: &str) -> String {
    if line.chars().count() <= LONGEST {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(LONGEST).collect();
    cut.push('…');
    cut
}

/// Whether a run of characters is words and not chance: no signs a short name
/// would not have, nearly all letters, digits and spaces in a long one, and a
/// word in it that can be said.
fn reads(line: &str) -> bool {
    let chars = line.chars().count();
    if chars < 6 {
        return false;
    }
    // Capitals and digits by turns are a table's bytes, not a name.
    let bytes: Vec<char> = line.chars().filter(|c| c.is_alphanumeric()).collect();
    let mixes = bytes
        .windows(2)
        .filter(|w| w[0].is_ascii_digit() != w[1].is_ascii_digit())
        .count();
    let shouted = !line.chars().any(char::is_lowercase);
    if shouted && (mixes > 1 && mixes * 6 > bytes.len() || mixes > 0 && chars < 8) {
        return false;
    }
    let odd = line.chars().filter(|&c| !usual(c)).count();
    if odd > 0 && (chars < 16 || odd * 8 > chars) {
        return false;
    }
    line.split(|c: char| !c.is_alphabetic()).any(spoken)
}

/// Letters English and Turkish are written with, digits, and the signs names,
/// paths and versions use.
fn usual(c: char) -> bool {
    c.is_ascii_alphanumeric() || " .,:/_-".contains(c) || "çğıöşüâîûÇĞİÖŞÜÂÎÛ".contains(c)
}

/// Four letters or more with a vowel, capitals where words have them, and not
/// one letter over and over.
fn spoken(word: &str) -> bool {
    let letters: Vec<char> = word.chars().collect();
    if letters.windows(3).any(|w| w[0] == w[1] && w[1] == w[2]) {
        return false;
    }
    let turns = letters
        .windows(2)
        .filter(|w| w[0].is_lowercase() && w[1].is_uppercase())
        .count();
    let vowels = letters
        .iter()
        .filter(|c| "aeiouyıöüâîûAEIOUYİÖÜÂÎÛ".contains(**c) || !c.is_ascii())
        .count();
    letters.len() >= 4 && turns * 4 <= letters.len() && vowels * 6 >= letters.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> String {
        flow(&Ends::whole(bytes)).bounded().text()
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Eight);
        let mut w8 = e.write_header().unwrap();
        w8.write_image_data(&vec![7; (w * h) as usize]).unwrap();
        w8.finish().unwrap();
        out
    }

    #[test]
    fn an_unknown_file_is_its_words_and_its_first_bytes() {
        let mut b = vec![0u8, 1, 2, 0xff];
        b.extend(b"SAVEGAME\0\x01\x02Player Name\0\x03aaa\0xQzRtEbNm\0\x07\x07");
        b.extend("Şehir haritası".encode_utf16().flat_map(u16::to_le_bytes));
        b.extend([0, 0, 9]);
        let t = text(&b);
        assert!(t.contains("SAVEGAME\nPlayer Name\nŞehir haritası\n"), "{t}");
        assert!(!t.contains("xQzRtEbNm"), "{t}");
        assert!(t.contains("0000  00 01 02 ff 53 41 56 45  ····SAVE"), "{t}");
    }

    #[test]
    fn a_file_with_nothing_to_read_says_so() {
        let b: Vec<u8> = (0..4096u32).map(|n| (n * 37 % 7) as u8).collect();
        assert!(text(&b).contains("There is no readable text in it."));
    }

    #[test]
    fn pictures_in_it_are_shown_once_each() {
        let (big, small) = (png(40, 30), png(8, 8));
        let mut b = vec![0u8; 50];
        for p in [&big, &small, &big] {
            b.extend(p.iter());
            b.extend([0u8; 9]);
        }
        // One whose end is missing is no picture.
        b.extend(&big[..big.len() - 6]);
        let flow = flow(&Ends::whole(&b)).bounded();
        let pictures = flow
            .blocks
            .iter()
            .filter(|b| matches!(b, scour_flow::Block::Picture(_)))
            .count();
        assert_eq!(pictures, 1);
    }

    #[test]
    fn chance_words_in_packed_bytes_are_left() {
        // A generator's bytes, none more often than another, and a sentence.
        let mut x = 7u32;
        let mut b: Vec<u8> = (0..60_000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as u8
            })
            .collect();
        b.extend(b"\0A sentence somebody wrote\0");
        assert!(is_packed(&b));
        assert!(text(&b).starts_with("Text in it\nA sentence somebody wrote\nIts first"));
    }

    #[test]
    fn a_photograph_in_it_is_found_whole() {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2];
        // Its sides, 30 high and 40 wide, then a scan with an escaped 0xff.
        jpeg.extend([0xff, 0xc0, 0, 8, 8, 0, 30, 0, 40, 1]);
        jpeg.extend([
            0xff, 0xda, 0, 3, 0, 5, 0xff, 0, 6, 0xff, 0xd1, 7, 0xff, 0xd9,
        ]);
        let whole = jpeg.len();
        jpeg.extend([1, 2, 3]);
        assert_eq!(jpeg_of(&jpeg), Some((whole, 40, 30)));
        assert_eq!(jpeg_of(&jpeg[..whole - 1]), None);
    }

    #[test]
    fn words_are_told_from_chance() {
        for yes in [
            "Player Name",
            "libssl.so.3",
            "Türkçe metin",
            "GetProcAddress",
            "https://example.com/a?b=c",
            "GL_EXT_texture3D",
            "WINDOWS-1254",
        ] {
            assert!(reads(yes), "{yes}");
        }
        for no in [
            "8ØËOC!",
            "BFDbE~I",
            "JØEŞPLR",
            "kÁHr @",
            "aaa",
            "123456",
            "tnglkz",
            "xQzRtEbN",
            "7JA5A0DZIFP",
            "AAAAAAAAAA",
            "6:BBINJ",
        ] {
            assert!(!reads(no), "{no}");
        }
    }
}
