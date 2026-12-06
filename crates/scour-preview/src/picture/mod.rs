//! Pictures no face decodes by itself, drawn here once for both: the window
//! shows the pixels, the page's bridge sends them as a PNG. What a browser
//! and the window both decode — JPEG, PNG, GIF, WebP, BMP — is not here, and
//! neither is a PDF's page or a TIFF's (`pages`).
//!
//! Three ways in:
//! - **decoded**: TGA, QOI, DDS, Radiance HDR and OpenEXR (tone-mapped),
//!   the PNM family, JPEG 2000, X bitmaps and pixmaps, cursors, Apple's
//!   icons, a DIB;
//! - **a camera's raw file**: every maker writes a JPEG of the shot beside
//!   the sensor's data, and that is what is shown;
//! - **the picture a program keeps of its document**: Krita's and
//!   OpenRaster's merged image, Sketch's, Pages', Numbers' and Keynote's,
//!   XMind's, CorelDRAW's, Affinity's, Blender's, InDesign's, an EPS
//!   file's preview, Illustrator's where its pages cannot be drawn
//!   (`doc::pdf_by_another_name`). A 3MF is a model, drawn as one
//!   (`scour-mesh`);
//! - **drawn from its records**: Windows' metafiles, EMF and WMF, gzipped
//!   or not, written as SVG by `scour-vector` and drawn as an SVG is.
//!
//! A file is drawn only when its first bytes say it is what its name says:
//! an `.hdr` or a `.dds` is as often a text file, and stays one.

mod embedded;
mod icons;
mod raw;
mod xbitmap;

#[cfg(test)]
mod tests;

use std::io::Read as _;
use std::path::Path;

use image::{DynamicImage, ImageFormat};

use crate::doc::PageImage;

/// A file read whole is no larger than this; a camera's preview is read
/// from its part of the file.
const MOST_READ: u64 = 256 << 20;
/// The bytes a decoder may take, pixels included: a 16k by 16k picture.
const MOST_ALLOC: u64 = 1 << 30;
/// A side decoded at most by the readers here that count their own pixels.
const MOST_SIDE: u32 = 16_384;

/// How a format is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    Decoded(ImageFormat),
    Jpeg2000,
    Raw,
    Cursor,
    Animated,
    Dib,
    Icns,
    Xbm,
    Xpm,
    /// A ZIP holding a picture of itself, by the names its program writes.
    Zip(&'static [&'static str]),
    Blend,
    Eps,
    /// Illustrator's: a PDF's thumbnail in its XMP, or a PostScript one's
    /// preview, as an EPS keeps it.
    Illustrator,
    /// A thumbnail in the file's XMP, as base64: InDesign's.
    Xmp,
    /// The largest PNG the file holds as it is: Affinity's.
    Scan,
    /// A metafile's records, played: EMF, WMF, and either gzipped.
    Metafile,
}

fn reader(ext: &str) -> Option<Reader> {
    use Reader::*;
    Some(match ext {
        "tga" => Decoded(ImageFormat::Tga),
        "qoi" => Decoded(ImageFormat::Qoi),
        "dds" => Decoded(ImageFormat::Dds),
        "hdr" => Decoded(ImageFormat::Hdr),
        "exr" => Decoded(ImageFormat::OpenExr),
        "pbm" | "pgm" | "ppm" | "pnm" | "pam" => Decoded(ImageFormat::Pnm),
        "jp2" | "j2k" | "j2c" | "jpf" | "jpx" => Jpeg2000,
        e if raw::EXTENSIONS.contains(&e) => Raw,
        "cur" => Cursor,
        "ani" => Animated,
        "dib" => Dib,
        "icns" => Icns,
        "xbm" => Xbm,
        "xpm" => Xpm,
        "kra" => Zip(&["mergedimage.png", "preview.png"]),
        "ora" => Zip(&["mergedimage.png", "Thumbnails/thumbnail.png"]),
        "sketch" => Zip(&["previews/preview.png"]),
        "pages" | "numbers" => Zip(&[
            "preview.jpg",
            "QuickLook/Thumbnail.jpg",
            "preview-web.jpg",
            "preview-micro.jpg",
        ]),
        "xmind" => Zip(&["Thumbnails/thumbnail.png", "Thumbnails/thumbnail.jpg"]),
        "cdr" => Zip(&[
            "metadata/thumbnails/thumbnail.bmp",
            "previews/thumbnail.png",
        ]),
        "procreate" => Zip(&["QuickLook/Thumbnail.png"]),
        "odg" | "otg" => Zip(&["Thumbnails/thumbnail.png"]),
        "blend" => Blend,
        "eps" | "epsf" | "epsi" => Eps,
        "ai" | "ait" => Illustrator,
        "indd" | "indt" => Xmp,
        "afdesign" | "afphoto" | "afpub" | "af" => Scan,
        "emf" | "wmf" | "emz" | "wmz" => Metafile,
        _ => return None,
    })
}

fn reader_of(path: &Path) -> Option<Reader> {
    let f = scour_formats::of_path(path).filter(|f| f.direct)?;
    reader(f.ext)
}

/// Drawn here by its name: what the window asks for instead of decoding it,
/// and what the bridge draws instead of sending its bytes.
pub fn draws(path: &Path) -> bool {
    reader_of(path).is_some()
}

/// Drawn here by its name, and its first bytes say it is that picture: a
/// face shows this file as a picture, not as the text it may also be.
pub fn draws_this(path: &Path) -> bool {
    let Some(r) = reader_of(path) else {
        return false;
    };
    let mut head = [0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    is(r, &head[..n])
}

/// Whether `head`, a file's first bytes, is what `r` reads.
fn is(r: Reader, head: &[u8]) -> bool {
    use Reader::*;
    match r {
        Decoded(ImageFormat::Tga) => icons::is_tga(head),
        Decoded(ImageFormat::Qoi) => head.starts_with(b"qoif"),
        Decoded(ImageFormat::Dds) => head.starts_with(b"DDS "),
        Decoded(ImageFormat::Hdr) => head.starts_with(b"#?RADIANCE") || head.starts_with(b"#?RGBE"),
        Decoded(ImageFormat::OpenExr) => head.starts_with(&[0x76, 0x2f, 0x31, 0x01]),
        Decoded(ImageFormat::Pnm) => {
            head.len() > 2
                && head[0] == b'P'
                && (b'1'..=b'7').contains(&head[1])
                && head[2].is_ascii_whitespace()
        }
        Decoded(_) => false,
        Jpeg2000 => {
            head.starts_with(&[0, 0, 0, 0x0c, b'j', b'P', b' ', b' '])
                || head.starts_with(&[0xff, 0x4f, 0xff, 0x51])
        }
        Raw => raw::is(head),
        Cursor => head.starts_with(&[0, 0, 2, 0]),
        Animated => head.starts_with(b"RIFF") && head.get(8..12) == Some(b"ACON"),
        Dib => icons::is_dib(head),
        Icns => head.starts_with(b"icns"),
        Xbm => xbitmap::is_xbm(head),
        Xpm => xbitmap::is_xpm(head),
        Zip(_) => head.starts_with(b"PK\x03\x04"),
        Blend => embedded::is_blend(head),
        Eps => embedded::is_eps(head),
        Illustrator => head.starts_with(b"%PDF-") || embedded::is_eps(head),
        Xmp => head.starts_with(&embedded::INDESIGN),
        Scan => head.starts_with(&[0x00, 0xff, b'K', b'A']),
        Metafile => scour_vector::is_metafile(head),
    }
}

/// The picture, no larger than `side` on its longer edge: smaller ones are
/// left their size, which the face scales. None when it is not one.
pub fn draw(path: &Path, side: u32) -> Option<PageImage> {
    let r = reader_of(path)?;
    let side = side.clamp(16, 4096);
    let img = match r {
        Reader::Raw => return raw::preview(path, side).map(|i| fit(i, side)),
        Reader::Metafile => {
            let drawing = scour_vector::draw(&read_whole(path)?)?;
            return crate::pages::svg_data_fitting(drawing.svg.as_bytes(), side);
        }
        Reader::Zip(names) => embedded::member(path, names)?,
        Reader::Blend => embedded::blend(path)?,
        Reader::Eps => embedded::eps(path)?,
        Reader::Illustrator => embedded::xmp(path).or_else(|| embedded::eps(path))?,
        Reader::Xmp => embedded::xmp(path)?,
        Reader::Scan => embedded::largest_png(&read_whole(path)?)?,
        _ => {
            let bytes = read_whole(path)?;
            if !is(r, &bytes) {
                return None;
            }
            match r {
                Reader::Decoded(format) => tone_mapped(decode(&bytes, Some(format))?),
                Reader::Jpeg2000 => jpeg2000(&bytes, side)?,
                Reader::Cursor => icons::cursor(&bytes)?,
                Reader::Animated => icons::animated(&bytes)?,
                Reader::Dib => icons::dib(&bytes)?,
                Reader::Icns => icons::icns(&bytes)?,
                Reader::Xbm => xbitmap::xbm(&bytes)?,
                Reader::Xpm => xbitmap::xpm(&bytes)?,
                _ => return None,
            }
        }
    };
    Some(fit(img, side))
}

/// The whole file, when it is no larger than a picture read whole may be.
fn read_whole(path: &Path) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len == 0 || len > MOST_READ {
        return None;
    }
    let mut out = Vec::with_capacity(len as usize);
    f.read_to_end(&mut out).ok()?;
    Some(out)
}

/// Decoded by the `image` crate, under a bound on what it may allocate; the
/// format guessed from the bytes when none is given.
fn decode(bytes: &[u8], format: Option<ImageFormat>) -> Option<DynamicImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes));
    match format {
        Some(f) => r.set_format(f),
        None => r = r.with_guessed_format().ok()?,
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST_ALLOC);
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    r.limits(limits);
    let tiff = format == Some(ImageFormat::Tiff)
        || (format.is_none() && (bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")));
    match r.decode() {
        Ok(img) => Some(img),
        // A palette's TIFF, which `image` refuses.
        Err(_) if tiff => crate::pages::tiff_bytes(bytes)
            .filter(|i| i.width() <= MOST_SIDE && i.height() <= MOST_SIDE)
            .map(DynamicImage::ImageRgba8),
        Err(_) => None,
    }
}

/// A picture in light, not in screen colours — Radiance's and OpenEXR's —
/// brought to the screen: exposed for its own average, its highlights
/// rolled off (Reinhard), and made sRGB. Every other picture as it is.
fn tone_mapped(img: DynamicImage) -> DynamicImage {
    if !matches!(
        img,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    ) {
        return img;
    }
    let mut px = img.into_rgba32f();
    let luminance = |p: &[f32]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let n = (px.width() as f64 * px.height() as f64).max(1.0);
    let log_sum: f64 = px
        .pixels()
        .map(|p| f64::from(luminance(&p.0).max(0.0) + 1e-4).ln())
        .sum();
    let average = (log_sum / n).exp() as f32;
    let exposure = 0.18 / average.max(1e-4);
    for p in px.pixels_mut() {
        for c in &mut p.0[..3] {
            let v = (*c * exposure).max(0.0);
            *c = (v / (1.0 + v)).powf(1.0 / 2.2);
        }
        p.0[3] = p.0[3].clamp(0.0, 1.0);
    }
    DynamicImage::ImageRgba32F(px)
}

/// A JPEG 2000 picture, in a JP2 box or a bare codestream: decoded at the
/// resolution level nearest above `side`, which the format keeps apart.
fn jpeg2000(bytes: &[u8], side: u32) -> Option<DynamicImage> {
    use hayro_jpeg2000::{ColorSpace, DecodeSettings, DecoderContext, Image};
    let settings = DecodeSettings {
        target_resolution: Some((side, side)),
        ..DecodeSettings::default()
    };
    let image = Image::new(bytes, &settings).ok()?;
    let (w, h) = (image.width(), image.height());
    if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE {
        return None;
    }
    let alpha = image.has_alpha();
    let space = image.color_space().clone();
    let mut ctx = DecoderContext::default();
    let data = image.decode(&mut ctx).ok()?.data_u8();
    let colours = space.num_channels() as usize;
    let step = colours + usize::from(alpha);
    let count = w as usize * h as usize;
    if step == 0 || data.len() < count * step {
        return None;
    }
    let mut rgba = Vec::with_capacity(count * 4);
    for p in data.chunks_exact(step).take(count) {
        let a = if alpha { p[colours] } else { 255 };
        let [r, g, b] = match (&space, colours) {
            (ColorSpace::Gray, _) | (_, 1) => [p[0]; 3],
            (ColorSpace::CMYK, _) | (_, 4) => {
                let k = 255 - u16::from(p[3]);
                let ink = |c: u8| ((255 - u16::from(c)) * k / 255) as u8;
                [ink(p[0]), ink(p[1]), ink(p[2])]
            }
            _ => [p[0], p[1], p[2]],
        };
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    image::RgbaImage::from_raw(w, h, rgba).map(DynamicImage::ImageRgba8)
}

/// No larger than `side` a side; smaller left as it is.
fn fit(img: DynamicImage, side: u32) -> PageImage {
    let img = if img.width() > side || img.height() > side {
        img.resize(side, side, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    PageImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    }
}

/// Turned as the camera was held: the TIFF and EXIF orientation, 1 to 8.
fn oriented(img: DynamicImage, orientation: u16) -> DynamicImage {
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
