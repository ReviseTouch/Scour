//! Direct RGBA pixel buffers built off the drawing thread: Slint wraps a
//! [`SharedPixelBuffer`] on the UI thread without copying or decoding.

use std::io::Read;
use std::path::Path;

use image::{DynamicImage, ImageFormat, imageops::FilterType};

pub type RgbaBuf = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

const CACHED_CAP: u64 = 8 * 1024 * 1024;
const DIRECT_CAP: u64 = 48 * 1024 * 1024;
/// An SVG is parsed whole into a tree a few times its size: past this it is
/// a map or a dump, and the panel says so rather than stall.
const SVG_CAP: u64 = 16 * 1024 * 1024;

/// Wrap an OS-rendered RGBA [`scour_thumbs::native::Picture`] in a Slint buffer.
pub fn from_picture(p: scour_thumbs::native::Picture) -> Option<RgbaBuf> {
    let expected = (p.width as usize)
        .checked_mul(p.height as usize)?
        .checked_mul(4)?;
    if p.width == 0 || p.height == 0 || p.rgba.len() != expected {
        return None;
    }
    Some(RgbaBuf::clone_from_slice(&p.rgba, p.width, p.height))
}

/// Decode a cached thumbnail PNG off the drawing thread.
pub fn load_cached_png(path: &Path) -> Option<RgbaBuf> {
    let bytes = read_bounded(path, CACHED_CAP)?;
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::Png).ok()?;
    to_rgba_buf(img)
}

/// Decode a local picture the format table marks `direct` at preview
/// resolution, honouring JPEG EXIF orientation so phone photographs match the
/// desktop's file manager.
pub fn load_direct_image(path: &Path, max_px: u32) -> Option<RgbaBuf> {
    let f = scour_formats::of_path(path).filter(|f| f.direct)?;
    if matches!(f.ext, "psd" | "psb") {
        return photoshop(path, max_px.clamp(64, 2048));
    }
    if f.ext == "svg" {
        return svg(path, max_px.clamp(64, 2048));
    }
    let fmt = match f.ext {
        "jfif" => ImageFormat::Jpeg,
        ext => ImageFormat::from_extension(ext)?,
    };
    let bytes = read_bounded(path, DIRECT_CAP)?;
    let orient = if fmt == ImageFormat::Jpeg {
        jpeg_exif_orientation(&bytes)
    } else {
        1
    };
    let img = apply_orientation(
        image::load_from_memory_with_format(&bytes, fmt).ok()?,
        orient,
    );
    let side = max_px.clamp(64, 2048);
    let scaled = if img.width() > side || img.height() > side {
        img.resize(side, side, FilterType::Triangle)
    } else {
        img
    };
    to_rgba_buf(scaled)
}

/// A picture held in memory — a song's cover — no larger than `max_px` a side.
pub fn from_bytes(bytes: &[u8], max_px: u32) -> Option<RgbaBuf> {
    let img = image::load_from_memory(bytes).ok()?;
    let side = max_px.clamp(64, 2048);
    let scaled = if img.width() > side || img.height() > side {
        img.resize(side, side, FilterType::Triangle)
    } else {
        img
    };
    to_rgba_buf(scaled)
}

/// A Photoshop file's flattened picture, read from the file as it is scaled
/// (no size cap: it is never held whole); where that is not drawn — ZIP
/// compressed, a multichannel document — the JPEG thumbnail it keeps.
fn photoshop(path: &Path, side: u32) -> Option<RgbaBuf> {
    let open = || {
        std::fs::File::open(path)
            .ok()
            .map(|f| std::io::BufReader::with_capacity(1 << 16, f))
    };
    match scour_psd::composite(open()?, side) {
        Ok(p) => return Some(RgbaBuf::clone_from_slice(&p.rgba, p.width, p.height)),
        Err(scour_psd::Error::NotPsd) => return None,
        Err(_) => {}
    }
    let thumb = scour_psd::thumbnail(open()?).ok()??;
    let img = image::load_from_memory_with_format(&thumb.jpeg, ImageFormat::Jpeg).ok()?;
    let mut rgba = img.into_rgba8();
    if thumb.bgr {
        for px in rgba.pixels_mut() {
            px.0.swap(0, 2);
        }
    }
    to_rgba_buf(DynamicImage::ImageRgba8(rgba))
}

/// An SVG drawn to `side` on its longer edge, up or down: it is a drawing, so
/// a 24-pixel icon fills the panel as sharply as a poster. Its `<text>` is set
/// in the system's fonts, found once, and only when a drawing has text.
fn svg(path: &Path, side: u32) -> Option<RgbaBuf> {
    use resvg::{tiny_skia, usvg};
    static FONTS: std::sync::LazyLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::LazyLock::new(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            std::sync::Arc::new(db)
        });
    let bytes = read_bounded(path, SVG_CAP)?;
    // A gzipped one (`.svg` holding svgz) cannot be looked into: it gets the fonts.
    let has_text = bytes.starts_with(&[0x1f, 0x8b]) || bytes.windows(5).any(|w| w == b"<text");
    let mut options = usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..Default::default()
    };
    if has_text {
        options.fontdb = FONTS.clone();
    }
    let tree = usvg::Tree::from_data(&bytes, &options).ok()?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let w = (size.width() * scale).round().clamp(1.0, side as f32) as u32;
    let h = (size.height() * scale).round().clamp(1.0, side as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia keeps its pixels premultiplied; Slint's buffer is straight.
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(RgbaBuf::clone_from_slice(&rgba, w, h))
}

fn to_rgba_buf(img: DynamicImage) -> Option<RgbaBuf> {
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    (w > 0 && h > 0).then(|| RgbaBuf::clone_from_slice(rgba.as_raw(), w, h))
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

fn apply_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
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
fn jpeg_exif_orientation(bytes: &[u8]) -> u16 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_validation_rejects_mismatched_buffers() {
        assert!(
            from_picture(scour_thumbs::native::Picture {
                width: 0,
                height: 2,
                rgba: vec![],
            })
            .is_none()
        );
        assert!(
            from_picture(scour_thumbs::native::Picture {
                width: 2,
                height: 2,
                rgba: vec![0; 12],
            })
            .is_none()
        );
        let ok = from_picture(scour_thumbs::native::Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
        })
        .expect("valid 2x1 RGBA");
        assert_eq!((ok.width(), ok.height()), (2, 1));
    }

    #[test]
    fn an_svg_is_drawn_to_the_side_asked_in_straight_colour() {
        let p = std::env::temp_dir().join(format!("scour-pixels-{}.svg", std::process::id()));
        std::fs::write(
            &p,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
                <rect width="10" height="10" fill="#ff0000"/>
                <rect x="10" width="10" height="10" fill="#0000ff" fill-opacity="0.5"/>
            </svg>"##,
        )
        .unwrap();
        let got = load_direct_image(&p, 200);
        std::fs::remove_file(&p).unwrap();
        let got = got.expect("drawn");
        // Up from 20 × 10, as a drawing is, to the side asked.
        assert_eq!((got.width(), got.height()), (200, 100));
        let at = |x: usize, y: usize| got.as_slice()[y * 200 + x];
        let red = at(50, 50);
        assert_eq!((red.r, red.g, red.b, red.a), (255, 0, 0, 255));
        // Half see-through blue stays full blue, not premultiplied to half.
        let blue = at(150, 50);
        assert_eq!((blue.r, blue.g, blue.b), (0, 0, 255));
        assert!((127..=128).contains(&blue.a), "{}", blue.a);
    }

    #[test]
    fn exif_orientation_reads_both_endiannesses() {
        // Minimal JPEG with APP1 Exif (big-endian MM, 1 IFD entry: tag 0x0112 = 6).
        let mut jpg = vec![
            0xff, 0xd8, 0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0x00,
            0x2a, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0xff, 0xd9,
        ];
        assert_eq!(jpeg_exif_orientation(&jpg), 6);

        // Little-endian II, tag 0x0112 = 3.
        jpg[12..36].copy_from_slice(&[
            b'I', b'I', 0x2a, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        assert_eq!(jpeg_exif_orientation(&jpg), 3);
    }
}
