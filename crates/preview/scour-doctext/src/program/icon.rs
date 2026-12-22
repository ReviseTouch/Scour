//! A Windows icon's bitmap made a PNG: its colours with their own
//! transparency at 32 bits, or by its mask at fewer.

/// Sides past this are no icon's.
const LARGEST: usize = 1024;

/// The largest picture in an `.ico` file.
pub(crate) fn of_file(b: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let count = usize::from(u16::from_le_bytes(b.get(4..6)?.try_into().ok()?));
    if b.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    b.get(6..)?
        .as_chunks::<16>()
        .0
        .iter()
        .take(count.min(64))
        .filter_map(|e| {
            let at = u32::from_le_bytes(e[12..].try_into().ok()?) as usize;
            png(b.get(at..)?)
        })
        .max_by_key(|&(_, w, h)| w * h)
}

/// An icon as a resource or an `.ico` entry holds it: a PNG as it is, a
/// bitmap — its colours above its mask, bottom row first — written as one.
pub(super) fn png(b: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if let Some((len, w, h)) = crate::raw::png_of(b) {
        return Some((b[..len].to_vec(), w, h));
    }
    let u32_at = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let header = u32_at(0)? as usize;
    let w = u32_at(4)? as usize;
    let h = u32_at(8)? as usize / 2;
    let bits = usize::from(u16::from_le_bytes(b.get(14..16)?.try_into().ok()?));
    if header < 40 || u32_at(16)? != 0 || w == 0 || h == 0 || w > LARGEST || h > LARGEST {
        return None;
    }
    let colours = match (bits, u32_at(32)? as usize) {
        (1 | 4 | 8, 0) => 1 << bits,
        (1 | 4 | 8, n) => n.min(256),
        (24 | 32, _) => 0,
        _ => return None,
    };
    let palette = b.get(header..header + colours * 4)?;
    let pixels = header + colours * 4;
    let line = (w * bits).div_ceil(32) * 4;
    let mask_line = w.div_ceil(32) * 4;
    let mask = pixels + line * h;
    let mut out = vec![0u8; w * h * 4];
    let mut clear = true;
    for y in 0..h {
        let row = b.get(pixels + line * (h - 1 - y)..)?.get(..line)?;
        let hidden = b
            .get(mask + mask_line * (h - 1 - y)..)
            .and_then(|m| m.get(..mask_line));
        for x in 0..w {
            let (bgr, alpha) = match bits {
                32 => (&row[x * 4..x * 4 + 3], row[x * 4 + 3]),
                24 => (&row[x * 3..x * 3 + 3], 255),
                _ => {
                    let byte = row[x * bits / 8];
                    let shift = 8 - bits - (x * bits % 8);
                    let i = usize::from(byte >> shift) & ((1 << bits) - 1);
                    (palette.get(i * 4..i * 4 + 3)?, 255)
                }
            };
            let masked = hidden.is_some_and(|m| m[x / 8] >> (7 - x % 8) & 1 == 1);
            let alpha = if bits < 32 && masked { 0 } else { alpha };
            clear &= alpha == 0;
            out[(y * w + x) * 4..][..4].copy_from_slice(&[bgr[2], bgr[1], bgr[0], alpha]);
        }
    }
    // Colours at 32 bits written before they had a transparency: all zero.
    if clear && bits == 32 {
        out.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[3] = 255);
    }
    Some((encoded(&out, w as u32, h as u32)?, w as u32, h as u32))
}

fn encoded(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bitmap icon of `w` by `h`: its header, colours, pixels and mask.
    fn bitmap(w: u32, h: u32, bits: u16, rest: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(40u32.to_le_bytes());
        b.extend(w.to_le_bytes());
        b.extend((h * 2).to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(bits.to_le_bytes());
        b.resize(40, 0);
        b.extend(rest);
        b
    }

    fn pixels(png: &[u8]) -> Vec<u8> {
        let mut r = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut out = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut out).unwrap();
        out
    }

    #[test]
    fn an_icons_bitmap_is_a_picture() {
        // One pixel over another: blue below, half-clear red above.
        let b = bitmap(
            1,
            2,
            32,
            &[255, 0, 0, 255, 0, 0, 255, 128, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        let (png, w, h) = png(&b).unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(pixels(&png), [255, 0, 0, 128, 0, 0, 255, 255]);
    }

    #[test]
    fn a_mask_clears_an_older_icon() {
        // Two colours, two pixels: the second is masked out.
        let mut rest = vec![0, 0, 0, 0, 255, 255, 255, 0];
        rest.extend([0b1000_0000, 0, 0, 0]);
        rest.extend([0b0100_0000, 0, 0, 0]);
        let (png, ..) = png(&bitmap(2, 1, 1, &rest)).unwrap();
        assert_eq!(pixels(&png), [255, 255, 255, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn what_is_cut_short_or_absurd_is_no_icon() {
        assert!(png(&bitmap(4, 4, 32, &[0; 8])).is_none());
        assert!(png(&bitmap(1 << 20, 1 << 20, 32, &[])).is_none());
        assert!(png(b"").is_none());
    }
}
