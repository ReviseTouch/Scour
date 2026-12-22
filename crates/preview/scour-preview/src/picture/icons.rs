//! Icons, cursors and the pictures with no mark of their own: a Windows
//! cursor (an icon file by another number), an animated one (its first
//! frame), a DIB (a BMP without its file header), Apple's icon file (its
//! largest picture), a TGA.

use image::{DynamicImage, ImageFormat};

/// A TGA has no mark: its header's colour map and image types are checked,
/// and a picture's size must be one.
pub(super) fn is_tga(head: &[u8]) -> bool {
    if head.len() < 18 {
        return false;
    }
    let map = head[1];
    let kind = head[2];
    let depth = head[16];
    let w = u16::from_le_bytes([head[12], head[13]]);
    let h = u16::from_le_bytes([head[14], head[15]]);
    map <= 1
        && matches!(kind, 1 | 2 | 3 | 9 | 10 | 11)
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
        && w > 0
        && h > 0
}

/// A DIB starts with its header's own size, one of the few Windows wrote;
/// many `.dib` files are whole BMPs, file header and all.
pub(super) fn is_dib(head: &[u8]) -> bool {
    if head.starts_with(b"BM") {
        return true;
    }
    let Some(b) = head.get(..16) else {
        return false;
    };
    let size = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let planes = if size == 12 {
        u16::from_le_bytes([b[8], b[9]])
    } else {
        u16::from_le_bytes([b[12], b[13]])
    };
    matches!(size, 12 | 40 | 52 | 56 | 64 | 108 | 124) && planes == 1
}

/// A cursor: an icon file whose type says cursor, which the icon decoder
/// reads as it is.
pub(super) fn cursor(bytes: &[u8]) -> Option<DynamicImage> {
    super::decode(bytes, Some(ImageFormat::Ico))
}

/// An animated cursor's first frame.
pub(super) fn animated(bytes: &[u8]) -> Option<DynamicImage> {
    let mut at = 12;
    let mut depth = 0;
    let mut end = bytes.len();
    while at + 8 <= end {
        let id = &bytes[at..at + 4];
        let n = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = at + 8;
        let stop = body.checked_add(n)?.min(bytes.len());
        if id == b"LIST" && depth == 0 && bytes.get(body..body + 4) == Some(b"fram") {
            depth = 1;
            end = stop;
            at = body + 4;
            continue;
        }
        if id == b"icon" {
            return cursor(&bytes[body..stop]);
        }
        at = body + n + (n & 1);
    }
    None
}

/// A DIB, given the file header a BMP decoder looks for.
pub(super) fn dib(bytes: &[u8]) -> Option<DynamicImage> {
    if bytes.starts_with(b"BM") {
        return super::decode(bytes, Some(ImageFormat::Bmp));
    }
    let size = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let (bits, used, compression) = if size == 12 {
        (u16::from_le_bytes([bytes[10], bytes[11]]), 0, 0)
    } else {
        let b = bytes.get(..36)?;
        (
            u16::from_le_bytes([b[14], b[15]]),
            u32::from_le_bytes([b[32], b[33], b[34], b[35]]),
            u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
        )
    };
    let entry = if size == 12 { 3 } else { 4 };
    let colours = if used > 0 {
        used.min(256)
    } else if bits <= 8 {
        1 << bits
    } else {
        0
    };
    // BI_BITFIELDS after a plain header: three masks before the pixels.
    let masks = if size == 40 && matches!(compression, 3 | 6) {
        if compression == 6 { 16 } else { 12 }
    } else {
        0
    };
    let offset = 14 + size + colours * entry + masks;
    let total = u32::try_from(bytes.len() + 14).ok()?;
    let mut file = Vec::with_capacity(bytes.len() + 14);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&total.to_le_bytes());
    file.extend_from_slice(&[0, 0, 0, 0]);
    file.extend_from_slice(&offset.to_le_bytes());
    file.extend_from_slice(bytes);
    super::decode(&file, Some(ImageFormat::Bmp))
}

/// Apple's icon file: its largest picture — a PNG or a JPEG 2000 in a
/// modern one, run-length coded colours and a mask in an old one.
pub(super) fn icns(bytes: &[u8]) -> Option<DynamicImage> {
    let total = (u32::from_be_bytes(bytes.get(4..8)?.try_into().ok()?) as usize).min(bytes.len());
    let mut at = 8;
    let mut best: Option<(u64, DynamicImage)> = None;
    let keep = |best: &mut Option<(u64, DynamicImage)>, img: DynamicImage| {
        let area = u64::from(img.width()) * u64::from(img.height());
        if best.as_ref().is_none_or(|(a, _)| area > *a) {
            *best = Some((area, img));
        }
    };
    let mut planar: Vec<(&[u8; 4], &[u8])> = Vec::new();
    while at + 8 <= total {
        let kind: &[u8; 4] = bytes[at..at + 4].try_into().ok()?;
        let n = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        if n < 8 || at + n > total {
            break;
        }
        let data = &bytes[at + 8..at + n];
        if data.starts_with(b"\x89PNG") {
            if let Some(img) = super::decode(data, Some(ImageFormat::Png)) {
                keep(&mut best, img);
            }
        } else if data.starts_with(&[0, 0, 0, 0x0c, b'j', b'P'])
            || data.starts_with(&[0xff, 0x4f, 0xff, 0x51])
        {
            if let Some(img) = super::codecs::jpeg2000(data, 1024) {
                keep(&mut best, img);
            }
        } else {
            planar.push((kind, data));
        }
        at += n;
    }
    // The old kinds, by their side: colours and a mask of the same size.
    for (colours, mask, side) in [
        (b"it32", b"t8mk", 128u32),
        (b"ih32", b"h8mk", 48),
        (b"il32", b"l8mk", 32),
        (b"is32", b"s8mk", 16),
    ] {
        if best
            .as_ref()
            .is_some_and(|(a, _)| *a >= u64::from(side * side))
        {
            break;
        }
        let Some((_, data)) = planar.iter().find(|(k, _)| *k == colours) else {
            continue;
        };
        let alpha = planar.iter().find(|(k, _)| *k == mask).map(|(_, d)| *d);
        if let Some(img) = old_icon(data, alpha, side) {
            keep(&mut best, img);
        }
    }
    best.map(|(_, img)| img)
}

/// An old icon's colours, each channel run-length coded on its own, and its
/// mask, a byte a pixel.
fn old_icon(data: &[u8], alpha: Option<&[u8]>, side: u32) -> Option<DynamicImage> {
    let px = (side * side) as usize;
    // `it32` starts with four zero bytes.
    let data = if side == 128 && data.starts_with(&[0, 0, 0, 0]) {
        &data[4..]
    } else {
        data
    };
    let mut planes = vec![0u8; px * 3];
    let mut i = 0;
    for channel in 0..3 {
        let plane = &mut planes[channel * px..(channel + 1) * px];
        let mut o = 0;
        while o < px {
            let n = *data.get(i)?;
            i += 1;
            if n < 0x80 {
                let run = usize::from(n) + 1;
                let src = data.get(i..i + run)?;
                let take = run.min(px - o);
                plane[o..o + take].copy_from_slice(&src[..take]);
                i += run;
                o += take;
            } else {
                let run = usize::from(n) - 125;
                let v = *data.get(i)?;
                i += 1;
                let take = run.min(px - o);
                plane[o..o + take].fill(v);
                o += take;
            }
        }
    }
    let mut rgba = Vec::with_capacity(px * 4);
    for k in 0..px {
        let a = alpha.and_then(|m| m.get(k).copied()).unwrap_or(255);
        rgba.extend_from_slice(&[planes[k], planes[px + k], planes[2 * px + k], a]);
    }
    image::RgbaImage::from_raw(side, side, rgba).map(DynamicImage::ImageRgba8)
}

#[cfg(test)]
pub(super) fn old_icon_for_tests(
    data: &[u8],
    alpha: Option<&[u8]>,
    side: u32,
) -> Option<DynamicImage> {
    old_icon(data, alpha, side)
}
