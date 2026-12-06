//! The picture a program keeps of its document, for a file manager to show:
//! a PNG or a JPEG in a ZIP (Krita, OpenRaster, Sketch, Pages, Numbers,
//! XMind, CorelDRAW, 3MF, OpenDocument drawings), Blender's thumbnail
//! block, an EPS file's preview (a TIFF, or hexadecimal in its comments),
//! InDesign's in its XMP, Affinity's PNG as it is in the file.

use std::io::Read as _;
use std::path::Path;

use image::{DynamicImage, ImageFormat};

/// A member read whole is no larger than this.
const MOST_MEMBER: usize = 64 << 20;

/// InDesign's documents start with this GUID.
pub(super) const INDESIGN: [u8; 16] = [
    0x06, 0x06, 0xed, 0xf5, 0xd8, 0x1d, 0x46, 0xe5, 0xbd, 0x31, 0xef, 0xe7, 0xfe, 0x74, 0xb7, 0x1d,
];

/// The first of `names` the ZIP holds, decoded.
pub(super) fn member(path: &Path, names: &[&str]) -> Option<DynamicImage> {
    let bytes = scour_extract::zip::member(path, names, MOST_MEMBER)?;
    picture(&bytes)
}

/// A PNG, a JPEG (turned as its EXIF says) or a BMP, by its bytes.
fn picture(bytes: &[u8]) -> Option<DynamicImage> {
    let img = super::decode(bytes, None)?;
    Some(if bytes.starts_with(&[0xff, 0xd8]) {
        super::oriented(img, super::raw::jpeg_orientation(bytes))
    } else {
        img
    })
}

pub(super) fn is_blend(head: &[u8]) -> bool {
    head.starts_with(b"BLENDER") || head.starts_with(&[0x1f, 0x8b])
}

/// Blender's thumbnail: a `TEST` block near the start, its width and height
/// and then its pixels, bottom row first. A file saved compressed with gzip
/// is read through it; with Zstandard (Blender 3 and later, when asked)
/// it is not read.
pub(super) fn blend(path: &Path) -> Option<DynamicImage> {
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::with_capacity(4 << 20);
    let mut magic = [0u8; 2];
    let mut f = std::io::BufReader::new(file);
    f.read_exact(&mut magic).ok()?;
    let rest = std::io::Read::chain(&magic[..], f);
    if magic == [0x1f, 0x8b] {
        flate2::read::GzDecoder::new(rest)
            .take(16 << 20)
            .read_to_end(&mut head)
            .ok()?;
    } else {
        rest.take(16 << 20).read_to_end(&mut head).ok()?;
    }
    blend_thumbnail(&head)
}

fn blend_thumbnail(b: &[u8]) -> Option<DynamicImage> {
    if !b.starts_with(b"BLENDER") {
        return None;
    }
    // `BLENDER-v300` (pointers of 8 bytes, little-endian) up to Blender 4;
    // `BLENDER17-01v0500` after, whose blocks count in 64 bits.
    let (start, wide, le, large) = if b.get(7).is_some_and(u8::is_ascii_digit) {
        let size: usize = std::str::from_utf8(b.get(7..9)?).ok()?.parse().ok()?;
        (size, true, *b.get(12)? == b'v', true)
    } else {
        (12, *b.get(7)? == b'-', *b.get(8)? == b'v', false)
    };
    let i32_at = |at: usize| -> Option<i64> {
        let x: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        Some(i64::from(if le {
            i32::from_le_bytes(x)
        } else {
            i32::from_be_bytes(x)
        }))
    };
    let i64_at = |at: usize| -> Option<i64> {
        let x: [u8; 8] = b.get(at..at + 8)?.try_into().ok()?;
        Some(if le {
            i64::from_le_bytes(x)
        } else {
            i64::from_be_bytes(x)
        })
    };
    let (head_len, len_of): (usize, Box<dyn Fn(usize) -> Option<i64>>) = if large {
        // code, SDNA index, old pointer, length, count
        (32, Box::new(move |at| i64_at(at + 16)))
    } else if wide {
        // code, length, old pointer, SDNA index, count
        (24, Box::new(move |at| i32_at(at + 4)))
    } else {
        (20, Box::new(move |at| i32_at(at + 4)))
    };
    let mut at = start;
    for _ in 0..4096 {
        let code = b.get(at..at + 4)?;
        let len = usize::try_from(len_of(at)?).ok()?;
        let data = at + head_len;
        if code == b"TEST" {
            let w = usize::try_from(i32_at(data)?).ok()?;
            let h = usize::try_from(i32_at(data + 4)?).ok()?;
            if w == 0 || h == 0 || w > 2048 || h > 2048 {
                return None;
            }
            let px = b.get(data + 8..data + 8 + w * h * 4)?;
            let mut rgba = Vec::with_capacity(px.len());
            for row in px.chunks_exact(w * 4).rev() {
                rgba.extend_from_slice(row);
            }
            return image::RgbaImage::from_raw(w as u32, h as u32, rgba)
                .map(DynamicImage::ImageRgba8);
        }
        if code == b"ENDB" {
            return None;
        }
        at = data.checked_add(len)?;
    }
    None
}

pub(super) fn is_eps(head: &[u8]) -> bool {
    head.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6])
        || (head.starts_with(b"%!PS") && memchr::memmem::find(head, b"%%BeginPreview:").is_some())
}

/// An EPS file's preview: the TIFF a binary one carries beside its
/// PostScript, or the hexadecimal one in its comments, where 1 is ink.
/// Drawing the PostScript itself is an interpreter's work.
pub(super) fn eps(path: &Path) -> Option<DynamicImage> {
    let bytes = super::read_whole(path)?;
    if bytes.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6]) {
        let u = |at: usize| -> Option<usize> {
            Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
        };
        let (at, n) = (u(20)?, u(24)?);
        if n == 0 {
            return None;
        }
        return super::decode(bytes.get(at..at.checked_add(n)?)?, Some(ImageFormat::Tiff));
    }
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(16 << 20)]);
    let start = text.find("%%BeginPreview:")?;
    let mut lines = text[start..].lines();
    let mut head = lines
        .next()?
        .trim_start_matches("%%BeginPreview:")
        .split_whitespace()
        .map(str::parse::<usize>);
    let (w, h, depth) = (head.next()?.ok()?, head.next()?.ok()?, head.next()?.ok()?);
    if w == 0 || h == 0 || w * h > 1 << 24 || !matches!(depth, 1 | 2 | 4 | 8) {
        return None;
    }
    let mut data = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.starts_with("%%EndPreview") {
            break;
        }
        let hex = line.trim_start_matches('%');
        let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
        for pair in digits.as_chunks::<2>().0 {
            let s = std::str::from_utf8(pair).ok()?;
            data.push(u8::from_str_radix(s, 16).ok()?);
        }
    }
    let row = (w * depth).div_ceil(8);
    let most = (1u32 << depth) - 1;
    let mut grey = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let bit = x * depth;
            let byte = data.get(y * row + bit / 8).copied().unwrap_or(0);
            let v = (u32::from(byte) >> (8 - depth - bit % 8)) & most;
            grey.push((255 - v * 255 / most) as u8);
        }
    }
    image::GrayImage::from_raw(w as u32, h as u32, grey).map(DynamicImage::ImageLuma8)
}

/// InDesign's thumbnail, a JPEG in base64 in its XMP. The XMP is near the
/// file's start; past the first 32 MB it is not looked for.
pub(super) fn xmp(path: &Path) -> Option<DynamicImage> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    (&mut f).take(32 << 20).read_to_end(&mut bytes).ok()?;
    let mut best: Option<Vec<u8>> = None;
    let finder = memchr::memmem::Finder::new(b"xmpGImg:image");
    for at in finder.find_iter(&bytes) {
        let after = &bytes[at + 13..];
        // `<xmpGImg:image>…</xmpGImg:image>` or `xmpGImg:image="…"`.
        let (body, end) = match after.first() {
            Some(b'>') => (&after[1..], &b"<"[..]),
            Some(b'=') if after.get(1) == Some(&b'"') => (&after[2..], &b"\""[..]),
            _ => continue,
        };
        let Some(stop) = memchr::memmem::find(body, end) else {
            continue;
        };
        let text = String::from_utf8_lossy(&body[..stop])
            .replace("&#xA;", "")
            .replace("&#xD;", "");
        if let Some(jpeg) = base64(&text)
            && best.as_ref().is_none_or(|b| jpeg.len() > b.len())
        {
            best = Some(jpeg);
        }
    }
    picture(&best?)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The largest PNG a file holds as it is, by the size its header says.
pub(super) fn largest_png(bytes: &[u8]) -> Option<DynamicImage> {
    let finder = memchr::memmem::Finder::new(b"\x89PNG\r\n\x1a\n");
    let best = finder
        .find_iter(bytes)
        .take(64)
        .filter_map(|at| {
            let ihdr = bytes.get(at + 12..at + 24)?;
            if &ihdr[..4] != b"IHDR" {
                return None;
            }
            let w = u32::from_be_bytes(ihdr[4..8].try_into().ok()?);
            let h = u32::from_be_bytes(ihdr[8..12].try_into().ok()?);
            Some((u64::from(w) * u64::from(h), at))
        })
        .max_by_key(|&(area, _)| area)?;
    super::decode(&bytes[best.1..], Some(ImageFormat::Png))
}
