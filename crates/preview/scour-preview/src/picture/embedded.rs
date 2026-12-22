//! The picture a program keeps of its document, for a file manager to show:
//! a PNG or a JPEG in a ZIP (Krita, OpenRaster, Sketch, Pages, Numbers,
//! XMind, CorelDRAW, 3MF, OpenDocument drawings), Blender's thumbnail
//! block, an EPS file's preview (a TIFF, or hexadecimal in its comments),
//! InDesign's in its XMP, Affinity's PNG as it is in the file, AutoCAD's
//! in the part of a drawing its header points at, Visio's, Publisher's and
//! SolidWorks' in a stream of their compound file.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use image::{DynamicImage, ImageFormat};
use scour_extract::compound::{Compound, Kept, kept_picture};

/// A member read whole is no larger than this.
const MOST_MEMBER: usize = 64 << 20;

/// InDesign's documents start with this GUID.
pub(super) const INDESIGN: [u8; 16] = [
    0x06, 0x06, 0xed, 0xf5, 0xd8, 0x1d, 0x46, 0xe5, 0xbd, 0x31, 0xef, 0xe7, 0xfe, 0x74, 0xb7, 0x1d,
];

/// The first of `names` the ZIP holds, decoded — raster or Windows metafile.
pub(super) fn member(path: &Path, names: &[&str], side: u32) -> Option<DynamicImage> {
    let bytes = scour_extract::zip::member(path, names, MOST_MEMBER)?;
    if scour_vector::is_metafile(&bytes) {
        return metafile(&bytes, side);
    }
    picture(&bytes)
}

/// A Windows metafile's records, drawn to fit `side`.
fn metafile(bytes: &[u8], side: u32) -> Option<DynamicImage> {
    let drawing = scour_vector::draw(bytes)?;
    let page = crate::pages::svg_data_fitting(drawing.svg.as_bytes(), side)?;
    image::RgbaImage::from_raw(page.width, page.height, page.rgba).map(DynamicImage::ImageRgba8)
}

/// SolidWorks keeps its picture as a file of its own; the rest among the
/// document's properties.
const PREVIEW: &str = "PreviewPNG";
const PROPERTIES: &str = "\u{5}SummaryInformation";

fn opened(path: &Path) -> Option<Compound<std::fs::File>> {
    Compound::open(crate::open_file(path).ok()?)
}

/// Whether a compound file keeps a picture of itself: its properties read,
/// nothing drawn.
pub(super) fn keeps(path: &Path) -> bool {
    let Some(mut c) = opened(path) else {
        return false;
    };
    c.stream(PREVIEW, 8).is_some_and(|b| !b.is_empty())
        || c.stream(PROPERTIES, MOST_MEMBER)
            .is_some_and(|set| kept_picture(&set).is_some())
}

/// The picture a compound file keeps of itself.
pub(super) fn compound(path: &Path, side: u32) -> Option<DynamicImage> {
    let mut c = opened(path)?;
    if let Some(img) = c.stream(PREVIEW, MOST_MEMBER).and_then(|b| picture(&b)) {
        return Some(img);
    }
    let set = c.stream(PROPERTIES, MOST_MEMBER)?;
    match kept_picture(&set)? {
        Kept::Metafile(records) => metafile(records, side),
        Kept::Bitmap(rows) => super::icons::dib(rows),
    }
}

/// The first picture in a ZIP archive of images (such as a `.cbz` comic),
/// ordered by entry path and ignoring macOS resource forks.
pub(super) fn first_picture(path: &Path) -> Option<DynamicImage> {
    use scour_extract::zip::{Entry, load_central, read_raw};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut names = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut read = 0u64;
    if !load_central(&mut file, len, &mut names, &mut read, |e| entries.push(e)) {
        return None;
    }
    let is_pic = |name: &[u8]| {
        if name.ends_with(b"/") || name.starts_with(b"__MACOSX/") {
            return false;
        }
        let leaf = name
            .rsplit(|&b| b == b'/' || b == b'\\')
            .next()
            .unwrap_or(name);
        if leaf.starts_with(b".") {
            return false;
        }
        let Some(dot) = leaf.iter().rposition(|&b| b == b'.') else {
            return false;
        };
        let ext = &leaf[dot + 1..];
        [
            "jpg", "jpeg", "jfif", "jpe", "png", "webp", "gif", "bmp", "tif", "tiff",
        ]
        .iter()
        .any(|k| ext.eq_ignore_ascii_case(k.as_bytes()))
    };
    let mut candidates: Vec<Entry> = entries
        .into_iter()
        .filter(|e| !e.encrypted() && e.uncomp_size > 0 && e.uncomp_size <= MOST_MEMBER as u64)
        .filter(|e| is_pic(e.name_in(&names)))
        .collect();
    candidates.sort_by(|a, b| {
        a.name_in(&names)
            .iter()
            .map(u8::to_ascii_lowercase)
            .cmp(b.name_in(&names).iter().map(u8::to_ascii_lowercase))
    });
    for found in candidates.into_iter().take(4) {
        let mut raw = Vec::new();
        if !read_raw(&mut file, len, &found, &mut raw, &mut read) {
            continue;
        }
        let mut out = Vec::new();
        let mut inflate = flate2::Decompress::new(false);
        if scour_extract::inflate_whole(
            &mut inflate,
            found.method,
            &raw,
            found.uncomp_size,
            &mut out,
            MOST_MEMBER,
        ) && let Some(img) = picture(&out)
        {
            return Some(img);
        }
    }
    None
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

/// A drawing of AutoCAD's since release 13: `AC1012` to `AC1032`.
pub(super) fn is_dwg(head: &[u8]) -> bool {
    head.len() >= 6 && head.starts_with(b"AC10") && head[4..6].iter().all(u8::is_ascii_digit)
}

/// What a drawing's picture of itself starts with.
const DWG_PICTURE: [u8; 16] = [
    0x1f, 0x25, 0x6d, 0x07, 0xd4, 0x36, 0x28, 0x28, 0x9d, 0x57, 0xca, 0x3f, 0x9d, 0x44, 0x10, 0x2b,
];
/// A drawing's picture is a few hundred pixels a side; one larger than this
/// is not one.
const MOST_DWG_PICTURE: u32 = 16 << 20;

/// The picture AutoCAD saves in a drawing for a file dialog to show: a PNG
/// since 2013, a bitmap with no file header before. The header's byte 13
/// says where; there, after a mark, a list says what is kept and at which
/// byte of the file. Only that part is read, whatever the drawing weighs.
/// The drawing itself is another matter: its objects are a closed format.
pub(super) fn dwg(path: &Path) -> Option<DynamicImage> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 17];
    f.read_exact(&mut head).ok()?;
    if !is_dwg(&head) {
        return None;
    }
    let at = u32::from_le_bytes(head[13..17].try_into().ok()?);
    f.seek(SeekFrom::Start(u64::from(at))).ok()?;
    // The mark, the section's size, how many are listed, and the list:
    // a kind, where, and how long, nine bytes each.
    let mut list = [0u8; 16 + 4 + 1 + 9 * 8];
    let n = read_most(&mut f, &mut list);
    let list = list.get(..n)?;
    if !list.starts_with(&DWG_PICTURE) {
        return None;
    }
    let count = usize::from(*list.get(20)?).min(8);
    let mut kept: Vec<(u8, u32, u32)> = (0..count)
        .filter_map(|i| {
            let e = list.get(21 + i * 9..30 + i * 9)?;
            Some((
                e[0],
                u32::from_le_bytes(e[1..5].try_into().ok()?),
                u32::from_le_bytes(e[5..9].try_into().ok()?),
            ))
        })
        // 2 is the bitmap and 6 the PNG; 1 is a header of zeros, 3 a metafile.
        .filter(|&(kind, _, len)| matches!(kind, 2 | 6) && len > 0 && len <= MOST_DWG_PICTURE)
        .collect();
    kept.sort_by_key(|&(kind, _, _)| std::cmp::Reverse(kind));
    kept.into_iter().find_map(|(kind, start, len)| {
        f.seek(SeekFrom::Start(u64::from(start))).ok()?;
        let mut bytes = vec![0u8; len as usize];
        f.read_exact(&mut bytes).ok()?;
        if kind == 6 {
            super::decode(&bytes, Some(ImageFormat::Png))
        } else {
            super::icons::dib(&bytes)
        }
    })
}

/// As much of `buf` as the file still has.
fn read_most(f: &mut std::fs::File, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(got) => n += got,
        }
    }
    n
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
    let mut f = crate::open_file(path).ok()?;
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
