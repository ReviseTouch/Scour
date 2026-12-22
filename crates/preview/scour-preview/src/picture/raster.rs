//! Three plain pictures of the machines of their day: PC Paintbrush's
//! (`.pcx`), Silicon Graphics' (`.sgi`, `.rgb`, `.bw`) and Sun's (`.ras`).
//! Rows of samples, packed as runs; what a cut file lacks is left blank.

use image::{DynamicImage, RgbImage, RgbaImage};

const MOST_SIDE: usize = 1 << 15;
const MOST_PIXELS: usize = 1 << 26;

fn fits(w: usize, h: usize) -> bool {
    w > 0 && h > 0 && w <= MOST_SIDE && h <= MOST_SIDE && w * h <= MOST_PIXELS
}

pub(super) fn is_pcx(head: &[u8]) -> bool {
    matches!(head, [0x0a, 0 | 2..=5, 0 | 1, 1 | 2 | 4 | 8, ..]) && head.len() >= 128
}

pub(super) fn is_sgi(head: &[u8]) -> bool {
    matches!(head, [0x01, 0xda, 0 | 1, 1 | 2, 0, 1..=3, ..])
}

pub(super) fn is_sun(head: &[u8]) -> bool {
    head.starts_with(&[0x59, 0xa6, 0x6a, 0x95])
}

/// Planes of bits or bytes, a row of each in turn, by a palette of 16 in its
/// head or of 256 at its end.
pub(super) fn pcx(b: &[u8]) -> Option<DynamicImage> {
    if !is_pcx(b) {
        return None;
    }
    let at = |n: usize| usize::from(u16::from_le_bytes([b[n], b[n + 1]]));
    let w = (at(8) + 1).checked_sub(at(4))?;
    let h = (at(10) + 1).checked_sub(at(6))?;
    let (bits, planes, line) = (usize::from(b[3]), usize::from(b[65]), at(66));
    if !fits(w, h) || !(1..=4).contains(&planes) || line * 8 < w * bits {
        return None;
    }
    let rows = pcx_runs(&b[128..], line * planes * h, b[2] == 1);
    let colours: Vec<[u8; 3]> = match b.len().checked_sub(769) {
        Some(end) if bits == 8 && planes == 1 && b[end] == 12 => {
            b[end + 1..].as_chunks().0.to_vec()
        }
        _ if bits == 8 => (0..=255).map(|v| [v; 3]).collect(),
        // Two colours are black and white, whatever the palette says.
        _ if bits * planes == 1 => vec![[0; 3], [255; 3]],
        _ => b[16..64].as_chunks().0.to_vec(),
    };
    let sample = |x: usize, y: usize, plane: usize| -> usize {
        let row = (y * planes + plane) * line;
        let byte = usize::from(rows[row + x * bits / 8]);
        byte >> (8 - bits - x * bits % 8) & ((1 << bits) - 1)
    };
    Some(DynamicImage::ImageRgb8(RgbImage::from_fn(
        w as u32,
        h as u32,
        |x, y| {
            let (x, y) = (x as usize, y as usize);
            if bits == 8 && planes >= 3 {
                return image::Rgb([0, 1, 2].map(|p| sample(x, y, p) as u8));
            }
            let n = (0..planes).fold(0, |n, p| n | sample(x, y, p) << (p * bits));
            image::Rgb(colours.get(n).copied().unwrap_or_default())
        },
    )))
}

/// A byte with its two high bits set counts how many times the next stands.
fn pcx_runs(b: &[u8], len: usize, packed: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut bytes = b.iter().copied();
    while out.len() < len {
        let Some(c) = bytes.next() else { break };
        if packed && c >= 0xc0 {
            let Some(v) = bytes.next() else { break };
            out.resize((out.len() + usize::from(c & 0x3f)).min(len), v);
        } else {
            out.push(c);
        }
    }
    out.resize(len, 0);
    out
}

/// A plane a colour, bottom row first; packed, each row found by a table.
pub(super) fn sgi(b: &[u8]) -> Option<DynamicImage> {
    if !is_sgi(b) || b.len() < 512 {
        return None;
    }
    let u16_at = |at: usize| {
        Some(usize::from(u16::from_be_bytes(
            b.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let u32_at = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let (packed, wide) = (b[2] == 1, usize::from(b[3]));
    let w = u16_at(6)?;
    let h = if b[5] >= 2 { u16_at(8)? } else { 1 };
    let planes = if b[5] == 3 { u16_at(10)? } else { 1 };
    if !fits(w, h) || !(1..=64).contains(&planes) {
        return None;
    }
    let row = |plane: usize, y: usize| -> Vec<u8> {
        let n = plane * h + y;
        let mut out = Vec::with_capacity(w);
        if packed {
            let start = u32_at(512 + n * 4).unwrap_or(usize::MAX);
            sgi_runs(b.get(start..).unwrap_or_default(), wide, w, &mut out);
        } else {
            let from = 512 + n * w * wide;
            let samples = b.get(from.min(b.len())..).unwrap_or_default();
            out.extend(samples.chunks_exact(wide).take(w).map(|s| s[0]));
        }
        out.resize(w, 0);
        out
    };
    let shown = planes.min(4);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let rows: Vec<Vec<u8>> = (0..shown).map(|p| row(p, y)).collect();
        let to = (h - 1 - y) * w * 4;
        for (x, pixel) in out[to..to + w * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let s = |p: usize| rows[p][x];
            *pixel = match shown {
                1 => [s(0), s(0), s(0), 255],
                2 => [s(0), s(0), s(0), s(1)],
                3 => [s(0), s(1), s(2), 255],
                _ => [s(0), s(1), s(2), s(3)],
            };
        }
    }
    Some(DynamicImage::ImageRgba8(RgbaImage::from_raw(
        w as u32, h as u32, out,
    )?))
}

/// A count, its high bit saying as many follow as they are; else one stands
/// that many times. Two bytes a sample give their first.
fn sgi_runs(b: &[u8], wide: usize, w: usize, out: &mut Vec<u8>) {
    let mut samples = b.chunks_exact(wide);
    while out.len() < w {
        let Some(&c) = samples.next().and_then(|s| s.last()) else {
            return;
        };
        let n = usize::from(c & 0x7f);
        if n == 0 {
            return;
        }
        if c & 0x80 != 0 {
            out.extend(samples.by_ref().take(n).map(|s| s[0]));
        } else if let Some(v) = samples.next() {
            out.resize(out.len() + n, v[0]);
        }
    }
    out.truncate(w);
}

/// Rows of whole shorts, blue first, by a colour map or none.
pub(super) fn sun(b: &[u8]) -> Option<DynamicImage> {
    if !is_sun(b) {
        return None;
    }
    let word =
        |n: usize| Some(u32::from_be_bytes(b.get(n * 4..n * 4 + 4)?.try_into().ok()?) as usize);
    let (w, h, bits) = (word(1)?, word(2)?, word(3)?);
    let (kind, map_kind, map_len) = (word(5)?, word(6)?, word(7)?);
    if !fits(w, h) || !matches!(bits, 1 | 8 | 24 | 32) {
        return None;
    }
    let map = b.get(32..32usize.checked_add(map_len)?)?;
    let line = (w * bits).div_ceil(16) * 2;
    let body = &b[32 + map_len..];
    let rows = if kind == 2 {
        sun_runs(body, line * h)
    } else {
        let mut rows = body[..body.len().min(line * h)].to_vec();
        rows.resize(line * h, 0);
        rows
    };
    let third = map_len / 3;
    let colour = |n: usize| -> [u8; 3] {
        match map_kind {
            1 if n < third => [map[n], map[third + n], map[third * 2 + n]],
            _ if bits == 1 => [if n == 0 { 255 } else { 0 }; 3],
            _ => [n as u8; 3],
        }
    };
    // Kind 3 keeps red first.
    let turn = |c: [u8; 3]| if kind == 3 { c } else { [c[2], c[1], c[0]] };
    Some(DynamicImage::ImageRgb8(RgbImage::from_fn(
        w as u32,
        h as u32,
        |x, y| {
            let (x, row) = (x as usize, &rows[y as usize * line..][..line]);
            image::Rgb(match bits {
                1 => colour(usize::from(row[x / 8] >> (7 - x % 8) & 1)),
                8 => colour(usize::from(row[x])),
                24 => turn([row[x * 3], row[x * 3 + 1], row[x * 3 + 2]]),
                _ => turn([row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]]),
            })
        },
    )))
}

/// 128 begins a run: how many more, and of what; 0 more is itself.
fn sun_runs(b: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut bytes = b.iter().copied();
    while out.len() < len {
        match bytes.next() {
            None => break,
            Some(0x80) => match (bytes.next(), out.len()) {
                (Some(0) | None, _) => out.push(0x80),
                (Some(n), have) => {
                    let v = bytes.next().unwrap_or(0);
                    out.resize((have + usize::from(n) + 1).min(len), v);
                }
            },
            Some(v) => out.push(v),
        }
    }
    out.resize(len, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pcx_unpacks_its_runs_and_finds_its_palette() {
        let mut b = vec![0u8; 128];
        b[..4].copy_from_slice(&[10, 5, 1, 8]);
        // Three wide, two high; four bytes a line.
        b[8] = 2;
        b[10] = 1;
        b[65] = 1;
        b[66] = 4;
        b.extend([0xc3, 1, 0, 0xc4, 2]);
        b.push(12);
        let mut palette = vec![0u8; 768];
        palette[3..9].copy_from_slice(&[255, 0, 0, 0, 255, 0]);
        b.extend(palette);
        let p = pcx(&b).unwrap().to_rgb8();
        assert_eq!(p.dimensions(), (3, 2));
        assert_eq!((p[(2, 0)].0, p[(0, 1)].0), ([255, 0, 0], [0, 255, 0]));
        assert!(
            pcx(&b[..200]).is_some(),
            "a cut one is drawn as far as it goes"
        );
        assert!(!is_pcx(b"\x0a\x05\x01\x08"));
    }

    #[test]
    fn an_sgi_is_read_from_the_bottom_up() {
        let mut b = vec![0u8; 512];
        b[..12].copy_from_slice(&[1, 0xda, 1, 1, 0, 3, 0, 2, 0, 2, 0, 3]);
        // Each row's start, then a run of two and two as they are.
        let starts = 512 + 6 * 8;
        for n in 0..6u32 {
            b.extend((starts as u32 + n * 4).to_be_bytes());
        }
        b.extend([0; 24]);
        for (plane, v) in [10u8, 20, 30].into_iter().enumerate() {
            let _ = plane;
            b.extend([2, v, 0, 0]);
            b.extend([0x82, v + 1, v + 2, 0]);
        }
        let p = sgi(&b).unwrap().to_rgb8();
        assert_eq!(p[(0, 1)].0, [10, 20, 30], "the first row is the last");
        assert_eq!((p[(0, 0)].0, p[(1, 0)].0), ([11, 21, 31], [12, 22, 32]));
    }

    #[test]
    fn a_sun_raster_turns_its_colours() {
        let head = |kind: u32, len: u32| {
            [0x59a6_6a95u32, 2, 1, 24, len, kind, 0, 0]
                .into_iter()
                .flat_map(u32::to_be_bytes)
                .collect::<Vec<u8>>()
        };
        let plain = [head(1, 6), vec![1, 2, 3, 4, 5, 6]].concat();
        assert_eq!(sun(&plain).unwrap().to_rgb8()[(0, 0)].0, [3, 2, 1]);
        let packed = [head(2, 6), vec![0x80, 4, 9, 0x80, 0]].concat();
        let p = sun(&packed).unwrap().to_rgb8();
        assert_eq!(p[(1, 0)].0, [0x80, 9, 9]);
    }
}
