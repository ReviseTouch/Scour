//! A file's picture as straight RGBA, made off the drawing thread.

use crate::{File, format, thumbs};
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use std::io::Read;
use std::path::Path;

/// Rows of straight RGBA, `width * height * 4` bytes of them.
pub use scour_preview::doc::PageImage as Pixels;

const KEPT_CAP: u64 = 8 * 1024 * 1024;
const DIRECT_CAP: u64 = 48 * 1024 * 1024;
/// The most a picture is drawn at, a side.
const MOST: u32 = 2048;
/// The largest a desktop keeps a thumbnail.
const KEPT_MOST: u32 = 1024;

/// A picture decoded here, by its name: the format table's `direct`.
pub fn is_direct(name: &str) -> bool {
    format(name).is_some_and(|f| f.direct)
}

/// A drawing made here better than by any thumbnailer: SVG, which no Windows
/// shell draws.
pub fn is_drawing(name: &str) -> bool {
    format(name).is_some_and(|f| matches!(f.ext, "svg" | "svgz"))
}

/// The best picture of `file` for a preview `side` pixels wide: a thumbnail
/// sharp enough, else the system's or our own, whichever is quicker to a good
/// one, else a thumbnail too small. `picture`: it is one, not a document or a
/// film with one.
pub fn best(file: File<'_>, picture: bool, side: u32) -> Option<Pixels> {
    let File { name, path, .. } = file;
    let theirs = || {
        thumbs::native::available()
            .then(|| system(path, side))
            .flatten()
    };
    let ours = || picture.then(|| direct(file, side)).flatten();
    thumbs::cache::existing_for(name, side)
        .and_then(|p| kept(&p))
        .or_else(|| is_drawing(name).then(ours).flatten())
        .or_else(|| (side <= KEPT_MOST).then(theirs).flatten())
        .or_else(ours)
        .or_else(theirs)
        .or_else(|| thumbs::cache::existing(name).and_then(|p| kept(&p)))
        .or_else(|| {
            (!picture && file.video)
                .then(|| direct(file, side))
                .flatten()
        })
}

/// The system's own picture of a file.
pub(crate) fn system(path: &Path, side: u32) -> Option<Pixels> {
    thumbs::native::picture(path, side).and_then(from_system)
}

pub(crate) fn from_system(p: thumbs::native::Picture) -> Option<Pixels> {
    whole(p.width, p.height, p.rgba)
}

/// Only as many bytes as the size says, and some.
fn whole(width: u32, height: u32, rgba: Vec<u8>) -> Option<Pixels> {
    let bytes = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (bytes > 0 && rgba.len() == bytes).then_some(Pixels {
        width,
        height,
        rgba,
    })
}

/// A thumbnail the desktop keeps: a PNG.
pub(crate) fn kept(path: &Path) -> Option<Pixels> {
    from_png(&read_bounded(path, KEPT_CAP)?)
}

/// A PNG in memory, as it is: a desktop's icon.
pub fn from_png(bytes: &[u8]) -> Option<Pixels> {
    pixels(image::load_from_memory_with_format(bytes, ImageFormat::Png).ok()?)
}

/// A picture decoded here at preview resolution, a photograph turned as its
/// camera was held; or a video's first frame.
pub fn direct(file: File<'_>, side: u32) -> Option<Pixels> {
    let path = file.path;
    let side = side.clamp(64, MOST);
    let Some(f) = scour_formats::of_path(path).filter(|f| f.direct) else {
        return file.video.then(|| frame(path, side)).flatten();
    };
    if f.ext == "svg" {
        return scour_preview::pages::svg_fitting(path, side);
    }
    if scour_preview::picture::draws(path) {
        return scour_preview::picture::draw(path, side);
    }
    let fmt = match f.ext {
        "jfif" | "jpe" | "jif" | "jfi" | "mpo" => ImageFormat::Jpeg,
        ext => ImageFormat::from_extension(ext)?,
    };
    let bytes = read_bounded(path, DIRECT_CAP)?;
    let turned = if fmt == ImageFormat::Jpeg {
        jpeg_orientation(&bytes)
    } else {
        1
    };
    let img = image::load_from_memory_with_format(&bytes, fmt).ok()?;
    pixels(fitting(turn(img, turned), side))
}

/// A video's first frame.
pub(crate) fn frame(path: &Path, side: u32) -> Option<Pixels> {
    let f = scour_media::first_frame(path, side)?;
    Some(Pixels {
        width: f.width,
        height: f.height,
        rgba: f.rgba,
    })
}

/// A picture held in memory — a song's cover — no larger than `side`.
pub fn from_bytes(bytes: &[u8], side: u32) -> Option<Pixels> {
    let side = side.clamp(64, MOST);
    pixels(fitting(image::load_from_memory(bytes).ok()?, side))
}

/// One inside a document that flows: a panel is narrow, so no picture needs
/// more than 1,200 pixels across.
pub fn in_a_document(bytes: &[u8]) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    pixels(if img.width() > 1200 {
        img.resize(1200, 1200 * 4, FilterType::Triangle)
    } else {
        img
    })
}

/// A picture's own size, from its header, which is all that is read.
pub fn size_of(path: &Path) -> Option<(u32, u32)> {
    image::image_dimensions(path).ok()
}

/// Smaller when it does not fit, never larger.
fn fitting(img: DynamicImage, side: u32) -> DynamicImage {
    if img.width() > side || img.height() > side {
        img.resize(side, side, FilterType::Triangle)
    } else {
        img
    }
}

fn pixels(img: DynamicImage) -> Option<Pixels> {
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    whole(width, height, rgba.into_raw())
}

fn read_bounded(path: &Path, cap: u64) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > cap {
        return None;
    }
    let mut out = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .ok()?
        .take(cap)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

fn turn(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Read the TIFF Orientation tag (0x0112) from a JPEG's APP1 Exif segment.
pub(crate) fn jpeg_orientation(bytes: &[u8]) -> u16 {
    if bytes.len() < 4 || bytes[0..2] != [0xff, 0xd8] {
        return 1;
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() && bytes[i] == 0xff {
        let marker = bytes[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if seg_len < 2 || i + 2 + seg_len > bytes.len() {
            break;
        }
        let body = &bytes[i + 4..i + 2 + seg_len];
        if marker == 0xe1 && body.starts_with(b"Exif\0\0") {
            return tiff_orientation(&body[6..]).unwrap_or(1);
        }
        i += 2 + seg_len;
    }
    1
}

fn tiff_orientation(tiff: &[u8]) -> Option<u16> {
    if tiff.len() < 8 {
        return None;
    }
    let le = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = u32_at(4)? as usize;
    let entries = u16_at(ifd)? as usize;
    for n in 0..entries.min(64) {
        let base = ifd.checked_add(2)?.checked_add(n * 12)?;
        if u16_at(base)? == 0x0112 && u16_at(base + 2)? == 3 {
            let val = u16_at(base + 8)?;
            return (1..=8).contains(&val).then_some(val);
        }
    }
    None
}
