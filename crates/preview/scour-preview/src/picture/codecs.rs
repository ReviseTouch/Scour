//! Pure-Rust decoders for formats outside `image`'s core set: JPEG 2000,
//! JPEG XL, HEIC/HEIF/AVIF and Photoshop's flattened composite.

use std::io::{BufReader, Cursor};
use std::path::Path;

use image::{DynamicImage, ImageFormat, RgbaImage};

use super::{MOST_ALLOC, MOST_SIDE};

/// A JPEG XL bare codestream (`FF 0A`) or ISOBMFF container signature.
pub(super) fn is_jxl(head: &[u8]) -> bool {
    head.starts_with(&[0xff, 0x0a])
        || head.starts_with(&[
            0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a,
        ])
}

/// An ISO Base Media `ftyp` box carrying a HEIF, HEIC or AVIF brand `heifer` decodes.
pub(super) fn is_heif(head: &[u8]) -> bool {
    head.len() >= 12
        && matches!(
            heifer::check_file_type(head),
            heifer::FileTypeResult::Supported | heifer::FileTypeResult::MayBe
        )
}

/// A JPEG 2000 picture, in a JP2 box or a bare codestream: decoded at the
/// resolution level nearest above `side`, which the format keeps apart.
pub(super) fn jpeg2000(bytes: &[u8], side: u32) -> Option<DynamicImage> {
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
            (ColorSpace::CMYK, _) | (_, 4) => cmyk_to_rgb(p[0], p[1], p[2], p[3]),
            _ => [p[0], p[1], p[2]],
        };
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    RgbaImage::from_raw(w, h, rgba).map(DynamicImage::ImageRgba8)
}

/// A JPEG XL picture, first keyframe rendered to sRGB under an allocation cap.
pub(super) fn jxl(bytes: &[u8]) -> Option<DynamicImage> {
    use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, PixelFormat, RenderingIntent};
    let mut image = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(MOST_ALLOC as usize))
        .read(Cursor::new(bytes))
        .ok()?;
    if image.width() == 0
        || image.height() == 0
        || image.width() > MOST_SIDE
        || image.height() > MOST_SIDE
    {
        return None;
    }
    if !image.pixel_format().has_black() {
        image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Perceptual));
    }
    let render = image.render_frame(0).ok()?;
    let format = image.pixel_format();
    let mut stream = render.stream();
    let (w, h) = (stream.width(), stream.height());
    let ch = stream.channels() as usize;
    let count = usize::try_from(w)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)?;
    if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE || ch == 0 {
        return None;
    }
    let mut buf = vec![0u8; count.checked_mul(ch)?];
    stream.write_to_buffer(&mut buf);
    let rgba = match format {
        PixelFormat::Rgba if ch == 4 => buf,
        PixelFormat::Rgb if ch == 3 => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        PixelFormat::Gray if ch == 1 => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        PixelFormat::Graya if ch == 2 => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        PixelFormat::Cmyk if ch == 4 => buf
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let [r, g, b] = cmyk_to_rgb(p[0], p[1], p[2], p[3]);
                [r, g, b, 255]
            })
            .collect(),
        PixelFormat::Cmyka if ch == 5 => buf
            .as_chunks::<5>()
            .0
            .iter()
            .flat_map(|p| {
                let [r, g, b] = cmyk_to_rgb(p[0], p[1], p[2], p[3]);
                [r, g, b, p[4]]
            })
            .collect(),
        _ => return None,
    };
    RgbaImage::from_raw(w, h, rgba).map(DynamicImage::ImageRgba8)
}

/// A HEIC, HEIF or AVIF picture — still image at preview resolution directly
/// (so 48 MP grids never allocate a full canvas), else a sequence's first frame.
pub(super) fn heif(path: &Path, side: u32) -> Option<DynamicImage> {
    let open = || std::fs::File::open(path).ok().map(BufReader::new);
    let decode_opts = heifer::Options::new()
        .with_max_threads(1)
        .with_max_pixels(u64::from(MOST_SIDE) * u64::from(MOST_SIDE))
        .with_max_memory_bytes(MOST_ALLOC)
        .with_fallback_to_coded_color(true);
    let preview_opts = heifer::PreviewOptions::new(side, side).with_decode_options(decode_opts);
    if let Ok(img) = heifer::decode_reader_preview_rgba8(open()?, &preview_opts) {
        return RgbaImage::from_raw(img.width, img.height, img.data).map(DynamicImage::ImageRgba8);
    }
    let frame = heifer::decode_sequence_reader_frame_with_options(open()?, 0, &decode_opts).ok()?;
    let max = (1u32 << frame.bit_depth.clamp(8, 16)) - 1;
    let rgba: Vec<u8> = frame
        .data
        .iter()
        .map(|&s| ((u32::from(s) * 255 + max / 2) / max).min(255) as u8)
        .collect();
    RgbaImage::from_raw(frame.width, frame.height, rgba).map(DynamicImage::ImageRgba8)
}

/// A Photoshop file's flattened picture, read as it is scaled; where its
/// composite is unsupported (ZIP or multichannel), its embedded JPEG thumbnail.
pub(super) fn psd(path: &Path, side: u32) -> Option<DynamicImage> {
    let open = || {
        std::fs::File::open(path)
            .ok()
            .map(|f| BufReader::with_capacity(1 << 16, f))
    };
    match scour_psd::composite(open()?, side) {
        Ok(p) => {
            return RgbaImage::from_raw(p.width, p.height, p.rgba).map(DynamicImage::ImageRgba8);
        }
        Err(scour_psd::Error::NotPsd) => return None,
        Err(_) => {}
    }
    let thumb = scour_psd::thumbnail(open()?).ok()??;
    let mut rgba = super::decode(&thumb.jpeg, Some(ImageFormat::Jpeg))?.into_rgba8();
    if thumb.bgr {
        for px in rgba.pixels_mut() {
            px.0.swap(0, 2);
        }
    }
    Some(DynamicImage::ImageRgba8(rgba))
}

fn cmyk_to_rgb(c: u8, m: u8, y: u8, k: u8) -> [u8; 3] {
    let k = 255 - u16::from(k);
    let ink = |v: u8| ((255 - u16::from(v)) * k / 255) as u8;
    [ink(c), ink(m), ink(y)]
}
