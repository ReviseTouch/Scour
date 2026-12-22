//! Pictures no face decodes by itself, drawn here once for both: the window
//! shows the pixels, the page's bridge sends them as a PNG. What a browser
//! and the window both decode — JPEG, PNG, GIF, WebP, BMP — is not here, and
//! neither is a PDF's page or a TIFF's (`pages`).
//!
//! Three ways in:
//! - **decoded**: TGA, QOI, DDS, Radiance HDR and OpenEXR (tone-mapped),
//!   the PNM family, Farbfeld, JPEG 2000, JPEG XL, HEIC/HEIF/AVIF,
//!   Photoshop PSD/PSB, X bitmaps and pixmaps, cursors, Apple's icons, a DIB;
//! - **a camera's raw file**: every maker writes a JPEG of the shot beside
//!   the sensor's data, and that is what is shown;
//! - **the picture a program keeps of its document**: Krita's and
//!   OpenRaster's merged image, Sketch's, Pages', Numbers' and Keynote's,
//!   XMind's, CorelDRAW's, Affinity's, Blender's, InDesign's, an EPS
//!   file's preview, Illustrator's where its pages cannot be drawn
//!   (`doc::pdf_by_another_name`), Visio's and its like's among a compound
//!   file's properties. A 3MF is a model, drawn as one
//!   (`scour-mesh`);
//! - **drawn from its records**: Windows' metafiles, EMF and WMF, gzipped
//!   or not, written as SVG by `scour-vector` and drawn as an SVG is.
//!
//! A file is drawn only when its first bytes say it is what its name says:
//! an `.hdr` or a `.dds` is as often a text file, and stays one.

mod codecs;
mod dicom;
mod embedded;
mod icons;
mod raster;
mod raw;
#[cfg(any(windows, target_os = "macos"))]
mod system;
mod xbitmap;
mod xcf;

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
    Jxl,
    Heif,
    Psd,
    Svgz,
    Cbz,
    Raw,
    Cursor,
    Animated,
    Dib,
    Icns,
    Xbm,
    Xpm,
    Pcx,
    Sgi,
    Sun,
    Xcf,
    Dicom,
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
    /// The picture a drawing keeps of itself: AutoCAD's.
    Dwg,
    /// The one kept among a compound file's properties: Visio's, Publisher's,
    /// SolidWorks', Inventor's, 3ds Max's.
    Compound,
    /// A metafile's records, played: EMF, WMF, and either gzipped.
    Metafile,
    Dxf,
}

fn reader(ext: &str) -> Option<Reader> {
    use Reader::*;
    Some(match ext {
        "tga" | "tpic" => Decoded(ImageFormat::Tga),
        "qoi" => Decoded(ImageFormat::Qoi),
        "dds" => Decoded(ImageFormat::Dds),
        "hdr" | "rgbe" | "xyze" => Decoded(ImageFormat::Hdr),
        "exr" => Decoded(ImageFormat::OpenExr),
        "pbm" | "pgm" | "ppm" | "pnm" | "pam" => Decoded(ImageFormat::Pnm),
        "ff" => Decoded(ImageFormat::Farbfeld),
        "rle" => Decoded(ImageFormat::Bmp),
        "tif" | "tiff" | "geotiff" => Decoded(ImageFormat::Tiff),
        "jp2" | "j2k" | "j2c" | "jpc" | "jpf" | "jpx" => Jpeg2000,
        "jxl" => Jxl,
        "heic" | "heif" | "hif" | "heics" | "heifs" | "avif" => Heif,
        "psd" | "psb" => Psd,
        "svgz" => Svgz,
        "cbz" => Cbz,
        e if raw::EXTENSIONS.contains(&e) => Raw,
        "cur" => Cursor,
        "ani" => Animated,
        "dib" => Dib,
        "icns" => Icns,
        "xbm" => Xbm,
        "xpm" => Xpm,
        "pcx" => Pcx,
        "sgi" | "rgba" | "bw" => Sgi,
        "ras" | "sun" => Sun,
        "xcf" => Xcf,
        "dcm" | "dicom" => Dicom,
        "kra" => Zip(&["mergedimage.png", "preview.png"]),
        "ora" => Zip(&["mergedimage.png", "Thumbnails/thumbnail.png"]),
        "sketch" => Zip(&["previews/preview.png"]),
        "pages" | "numbers" | "key" | "kth" | "template" | "nmbtemplate" => Zip(&[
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
        "odg" | "otg" | "odc" | "odf" | "odi" | "oti" | "sxd" | "std" => {
            Zip(&["Thumbnails/thumbnail.png"])
        }
        "fcstd" => Zip(&["thumbnails/Thumbnail.png"]),
        "vsdx" | "vsdm" | "vstx" | "vstm" => Zip(&[
            "docProps/thumbnail.emf",
            "docProps/thumbnail.wmf",
            "docProps/thumbnail.jpeg",
            "docProps/thumbnail.jpg",
            "docProps/thumbnail.png",
        ]),
        "vsd" | "vst" | "vss" | "pub" | "max" | "sldprt" | "sldasm" | "slddrw" | "ipt" | "iam"
        | "idw" | "ipn" => Compound,
        "blend" | "blend1" => Blend,
        "eps" | "epsf" | "epsi" => Eps,
        "ai" | "ait" => Illustrator,
        "indd" | "indt" => Xmp,
        "afdesign" | "afphoto" | "afpub" | "af" => Scan,
        "dwg" | "dwt" => Dwg,
        "emf" | "wmf" | "emz" | "wmz" => Metafile,
        "dxf" => Dxf,
        _ => return None,
    })
}

fn reader_of(path: &Path) -> Option<Reader> {
    let f = scour_formats::of_path(path).filter(|f| f.direct)?;
    let r = reader(f.ext)?;
    // A drawing's own picture is a stamp of it; a plugin that draws the
    // drawing, where somebody has one, is the better answer.
    if r == Reader::Dwg && !crate::plugins::for_path(path).is_empty() {
        return None;
    }
    Some(r)
}

/// Drawn here by its name: what the window asks for instead of decoding it,
/// and what the bridge draws instead of sending its bytes.
pub fn draws(path: &Path) -> bool {
    reader_of(path).is_some()
}

/// A picture a browser draws directly from its bytes (such as AVIF), so the
/// bridge sends it whole rather than re-encoding it as PNG.
pub fn sent_whole(path: &Path) -> bool {
    scour_formats::of_path(path).is_some_and(|f| f.shown == scour_formats::Shown::Whole)
}

/// Drawn here by its name, and its first bytes say it is that picture: a
/// face shows this file as a picture, not as the text it may also be. A
/// document that may keep a picture of itself is asked whether it does.
pub fn draws_this(path: &Path) -> bool {
    let Some(r) = reader_of(path) else {
        return false;
    };
    if r == Reader::Compound {
        return embedded::keeps(path);
    }
    let mut head = [0u8; 4096];
    let n = crate::open_file(path)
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
        Decoded(ImageFormat::Farbfeld) => head.starts_with(b"farbfeld"),
        Decoded(ImageFormat::Bmp) => head.starts_with(b"BM"),
        Decoded(ImageFormat::Tiff) => {
            head.starts_with(b"II*\0")
                || head.starts_with(b"MM\0*")
                || head.starts_with(b"II+\0")
                || head.starts_with(b"MM\0+")
        }
        Decoded(_) => false,
        Jpeg2000 => {
            head.starts_with(&[0, 0, 0, 0x0c, b'j', b'P', b' ', b' '])
                || head.starts_with(&[0xff, 0x4f, 0xff, 0x51])
        }
        Jxl => codecs::is_jxl(head),
        Heif => codecs::is_heif(head),
        Psd => head.starts_with(b"8BPS"),
        Svgz => head.starts_with(&[0x1f, 0x8b]),
        Cbz => head.starts_with(b"PK\x03\x04"),
        Raw => raw::is(head),
        Cursor => head.starts_with(&[0, 0, 2, 0]),
        Animated => head.starts_with(b"RIFF") && head.get(8..12) == Some(b"ACON"),
        Dib => icons::is_dib(head),
        Icns => head.starts_with(b"icns"),
        Xbm => xbitmap::is_xbm(head),
        Xpm => xbitmap::is_xpm(head),
        Pcx => raster::is_pcx(head),
        Sgi => raster::is_sgi(head),
        Sun => raster::is_sun(head),
        Xcf => xcf::is_xcf(head),
        Dicom => dicom::is_dicom(head),
        Zip(_) => head.starts_with(b"PK\x03\x04"),
        Blend => embedded::is_blend(head),
        Eps => embedded::is_eps(head),
        Illustrator => head.starts_with(b"%PDF-") || embedded::is_eps(head),
        Xmp => head.starts_with(&embedded::INDESIGN),
        Scan => head.starts_with(&[0x00, 0xff, b'K', b'A']),
        Dwg => embedded::is_dwg(head),
        Compound => head.starts_with(&scour_extract::compound::COMPOUND),
        Metafile => scour_vector::is_metafile(head),
        Dxf => scour_vector::is_dxf(head),
    }
}

/// Formats where a system C/SIMD or hardware decoder (WIC, ImageIO, or a
/// Linux thumbnailer) beats pure-Rust CPU decoding when installed.
pub fn prefers_system(path: &Path) -> bool {
    matches!(reader_of(path), Some(Reader::Heif | Reader::Jxl))
}

/// Decodes in-memory image bytes (such as a service-rendered PNG) to RGBA.
pub fn decode_bytes(bytes: &[u8]) -> Option<PageImage> {
    if bytes.is_empty() {
        return None;
    }
    let rgba = decode(bytes, None)?.into_rgba8();
    Some(PageImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// The picture, no larger than `side` on its longer edge: smaller ones are
/// left their size, which the face scales. Tries the OS's native decoder
/// first where one exists, falling back immediately to pure Rust. A damaged
/// file that breaks a decoder has no picture: the thread asking goes on.
pub fn draw(path: &Path, side: u32) -> Option<PageImage> {
    std::panic::catch_unwind(|| drawn(path, side)).unwrap_or(None)
}

fn drawn(path: &Path, side: u32) -> Option<PageImage> {
    let r = reader_of(path)?;
    let side = side.clamp(16, 4096);
    // Not HDR or OpenEXR: the system draws them into eight bits and clips the
    // light, so a bright sky came out white on a Mac; the codec here maps it.
    #[cfg(any(windows, target_os = "macos"))]
    if matches!(
        r,
        Reader::Heif
            | Reader::Jxl
            | Reader::Jpeg2000
            | Reader::Psd
            | Reader::Decoded(
                ImageFormat::Tiff | ImageFormat::Dds | ImageFormat::Bmp | ImageFormat::Tga
            )
    ) && draws_this(path)
        && let Some(sys) = system::decode(path, side)
    {
        return Some(sys);
    }
    let img = match r {
        Reader::Raw => return raw::preview(path, side).map(|i| fit(i, side)),
        Reader::Heif => codecs::heif(path, side)?,
        Reader::Psd => codecs::psd(path, side)?,
        Reader::Svgz => return crate::pages::svg_fitting(path, side),
        Reader::Cbz => embedded::first_picture(path)?,
        Reader::Metafile => {
            let drawing = scour_vector::draw(&read_whole(path)?)?;
            return crate::pages::svg_data_fitting(drawing.svg.as_bytes(), side);
        }
        Reader::Dxf => {
            let drawing = scour_vector::dxf(&read_whole(path)?)?;
            return crate::pages::svg_data_fitting(drawing.svg.as_bytes(), side);
        }
        Reader::Zip(names) => embedded::member(path, names, side)?,
        Reader::Blend => embedded::blend(path)?,
        Reader::Eps => embedded::eps(path)?,
        Reader::Illustrator => embedded::xmp(path).or_else(|| embedded::eps(path))?,
        Reader::Xmp => embedded::xmp(path)?,
        Reader::Scan => embedded::largest_png(&read_whole(path)?)?,
        Reader::Dwg => embedded::dwg(path)?,
        Reader::Compound => embedded::compound(path, side)?,
        _ => {
            let bytes = read_whole(path)?;
            if !is(r, &bytes) {
                return None;
            }
            match r {
                Reader::Decoded(format) => {
                    let decoded = decode(&bytes, Some(format))?;
                    let shrunk = if decoded.width() > side || decoded.height() > side {
                        decoded.resize(side, side, image::imageops::FilterType::Triangle)
                    } else {
                        decoded
                    };
                    tone_mapped(shrunk)
                }
                Reader::Jpeg2000 => codecs::jpeg2000(&bytes, side)?,
                Reader::Jxl => codecs::jxl(&bytes)?,
                Reader::Cursor => icons::cursor(&bytes)?,
                Reader::Animated => icons::animated(&bytes)?,
                Reader::Dib => icons::dib(&bytes)?,
                Reader::Icns => icons::icns(&bytes)?,
                Reader::Xbm => xbitmap::xbm(&bytes)?,
                Reader::Xpm => xbitmap::xpm(&bytes)?,
                Reader::Pcx => raster::pcx(&bytes)?,
                Reader::Sgi => raster::sgi(&bytes)?,
                Reader::Sun => raster::sun(&bytes)?,
                Reader::Xcf => xcf::draw(&bytes, side)?,
                Reader::Dicom => dicom::draw(&bytes, side)?,
                _ => return None,
            }
        }
    };
    Some(fit(img, side))
}

/// The whole file, when it is no larger than a picture read whole may be.
fn read_whole(path: &Path) -> Option<Vec<u8>> {
    let mut f = crate::open_file(path).ok()?;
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
    let clean = |x: f32| {
        if x.is_finite() {
            x.clamp(0.0, 1e6)
        } else {
            0.0
        }
    };
    for p in px.pixels_mut() {
        p.0[0] = clean(p.0[0]);
        p.0[1] = clean(p.0[1]);
        p.0[2] = clean(p.0[2]);
        p.0[3] = if p.0[3].is_finite() {
            p.0[3].clamp(0.0, 1.0)
        } else {
            1.0
        };
    }
    let luminance = |p: &[f32]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let n = (px.width() as f64 * px.height() as f64).max(1.0);
    let log_sum: f64 = px
        .pixels()
        .map(|p| f64::from(luminance(&p.0) + 1e-4).ln())
        .sum();
    let average = (log_sum / n).exp() as f32;
    let exposure = if average.is_finite() && average > 1e-4 {
        0.18 / average
    } else {
        1.0
    };
    for p in px.pixels_mut() {
        for c in &mut p.0[..3] {
            let v = (*c * exposure).max(0.0);
            *c = (v / (1.0 + v)).powf(1.0 / 2.2);
        }
    }
    DynamicImage::ImageRgba32F(px)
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
