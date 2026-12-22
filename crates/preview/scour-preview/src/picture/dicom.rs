//! A picture a hospital's machine took (`.dcm`): its first frame, grey by the
//! window the machine set, or in colour. Pixels as they are, packed in runs,
//! or as a JPEG or a JPEG 2000 of up to eight bits; other packings are not
//! read. What it says of the patient is not shown.

use image::{DynamicImage, GrayImage, ImageFormat, RgbImage};

const MOST_PIXELS: usize = 1 << 26;
/// Elements looked through, and how deep one holds others.
const MOST_ELEMENTS: usize = 100_000;

pub(super) fn is_dicom(head: &[u8]) -> bool {
    head.get(128..132) == Some(b"DICM")
}

/// What the file says of its pixels.
#[derive(Default)]
struct Says<'a> {
    syntax: &'a str,
    parts: usize,
    /// Each colour's plane after the other, and not pixel by pixel.
    planes: bool,
    size: (usize, usize),
    bits: usize,
    stored: usize,
    signed: bool,
    inverted: bool,
    /// Brightness as it is stored, but for JPEG's.
    ybr: bool,
    window: Option<(f64, f64)>,
    slope: Option<(f64, f64)>,
    pixels: Option<&'a [u8]>,
    /// The pixels in pieces, each with its length: packed ones are.
    pieces: bool,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    named: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let out = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(out)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// The next element's number and its length; all ones is no length.
    fn head(&mut self) -> Option<((u16, u16), Option<usize>)> {
        let tag = (self.u16()?, self.u16()?);
        // An item's own marks have no kind, whatever the rest have.
        let long = if tag.0 == 0xfffe || !self.named {
            self.u32()?
        } else {
            let kind = self.take(2)?;
            if matches!(
                kind,
                b"OB"
                    | b"OW"
                    | b"OF"
                    | b"OD"
                    | b"OL"
                    | b"OV"
                    | b"SQ"
                    | b"UC"
                    | b"UN"
                    | b"UR"
                    | b"UT"
            ) {
                self.take(2)?;
                self.u32()?
            } else {
                u32::from(self.u16()?)
            }
        };
        Some((tag, (long != u32::MAX).then_some(long as usize)))
    }

    /// Past what an element of no length holds: items, and theirs.
    fn pass(&mut self) -> Option<()> {
        let mut deep = 1;
        for _ in 0..MOST_ELEMENTS {
            let (tag, len) = self.head()?;
            match (tag, len) {
                ((0xfffe, 0xe0dd), _) => deep -= 1,
                ((0xfffe, 0xe00d), _) => {}
                ((0xfffe, 0xe000), None) => {}
                (_, None) => deep += 1,
                (_, Some(n)) => {
                    self.take(n)?;
                }
            }
            if deep == 0 {
                return Some(());
            }
        }
        None
    }
}

fn text(b: &[u8]) -> &str {
    std::str::from_utf8(b)
        .unwrap_or("")
        .trim_matches(['\0', ' '])
}

/// The first of what may be several, `40\80`.
fn number(b: &[u8]) -> Option<f64> {
    text(b).split('\\').next()?.trim().parse().ok()
}

fn read(b: &[u8]) -> Option<Says<'_>> {
    let mut says = Says {
        parts: 1,
        bits: 8,
        ..Says::default()
    };
    let mut r = Reader {
        b,
        at: 132,
        named: true,
    };
    let (mut centre, mut width, mut slope, mut start) = (None, None, None, None);
    for _ in 0..MOST_ELEMENTS {
        // The first group is always one way; what follows is as it says.
        if r.named && r.b.get(r.at..r.at + 2)? != [2, 0] && says.syntax == "1.2.840.10008.1.2" {
            r.named = false;
        }
        let (tag, len) = r.head()?;
        if tag == (0x7fe0, 0x0010) {
            says.pieces = len.is_none();
            says.pixels = Some(match len {
                Some(n) => &b[r.at..(r.at + n).min(b.len())],
                None => &b[r.at..],
            });
            break;
        }
        let Some(len) = len else {
            r.pass()?;
            continue;
        };
        let v = r.take(len)?;
        let short = || {
            usize::from(v.first().copied().unwrap_or(0))
                | usize::from(v.get(1).copied().unwrap_or(0)) << 8
        };
        match tag {
            (0x0002, 0x0010) => says.syntax = text(v),
            (0x0028, 0x0002) => says.parts = short(),
            (0x0028, 0x0004) => {
                says.inverted = text(v) == "MONOCHROME1";
                says.ybr = text(v).starts_with("YBR");
            }
            (0x0028, 0x0006) => says.planes = short() == 1,
            (0x0028, 0x0010) => says.size.1 = short(),
            (0x0028, 0x0011) => says.size.0 = short(),
            (0x0028, 0x0100) => says.bits = short(),
            (0x0028, 0x0101) => says.stored = short(),
            (0x0028, 0x0103) => says.signed = short() == 1,
            (0x0028, 0x1050) => centre = number(v),
            (0x0028, 0x1051) => width = number(v),
            (0x0028, 0x1052) => start = number(v),
            (0x0028, 0x1053) => slope = number(v),
            _ => {}
        }
    }
    says.window = centre.zip(width);
    says.slope = slope.zip(start);
    Some(says)
}

pub(super) fn draw(b: &[u8], side: u32) -> Option<DynamicImage> {
    if !is_dicom(b) {
        return None;
    }
    let says = read(b)?;
    let pixels = says.pixels?;
    let (w, h) = says.size;
    let whole = matches!(says.parts, 1 | 3) && matches!(says.bits, 8 | 16);
    if w == 0 || h == 0 || w * h > MOST_PIXELS || !whole {
        return None;
    }
    if !says.pieces {
        return drawn(&says, pixels);
    }
    let first = pieces(pixels)?;
    match says.syntax.strip_prefix("1.2.840.10008.1.2.")? {
        "4.50" => super::decode(&first, Some(ImageFormat::Jpeg)),
        "4.90" | "4.91" => super::codecs::jpeg2000(&first, side),
        "5" => drawn(&says, &runs(&says, &first)?),
        _ => None,
    }
}

/// The first frame's bytes, its pieces joined: after a table of where each
/// frame starts, which may be empty, up to the second frame where it says.
fn pieces(b: &[u8]) -> Option<Vec<u8>> {
    let mut r = Reader {
        b,
        at: 0,
        named: false,
    };
    let (_, table) = r.head()?;
    let table = r.take(table?)?;
    let second = table
        .get(4..8)
        .map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize);
    let start = r.at;
    let mut out = Vec::new();
    while let Some(((0xfffe, 0xe000), Some(n))) = r.head() {
        if second.is_some_and(|s| r.at - 8 - start >= s) {
            break;
        }
        out.extend(r.take(n)?);
    }
    (!out.is_empty()).then_some(out)
}

/// Runs, a plane a byte of every sample, the high one first; given back as
/// plain samples, plane after plane.
fn runs(says: &Says, b: &[u8]) -> Option<Vec<u8>> {
    let len = says.size.0 * says.size.1;
    let wide = says.bits / 8;
    let word = |n: usize| {
        let at = b.get(n * 4..n * 4 + 4)?;
        Some(u32::from_le_bytes(at.try_into().ok()?) as usize)
    };
    if word(0)? != says.parts * wide {
        return None;
    }
    let mut out = vec![0u8; len * says.parts * wide];
    for part in 0..says.parts * wide {
        let mut bytes = b.get(word(part + 1)?..)?.iter().copied();
        let mut plane = Vec::with_capacity(len);
        while plane.len() < len {
            let Some(c) = bytes.next() else { break };
            match c {
                0..=127 => plane.extend(bytes.by_ref().take(usize::from(c) + 1)),
                128 => {}
                _ => {
                    let v = bytes.next().unwrap_or(0);
                    plane.resize(plane.len() + 257 - usize::from(c), v);
                }
            }
        }
        let (sample, byte) = (part / wide, wide - 1 - part % wide);
        for (n, v) in plane.into_iter().take(len).enumerate() {
            // As a file that is not packed has them: pixel by pixel.
            let at = if says.planes {
                sample * len + n
            } else {
                n * says.parts + sample
            };
            out[at * wide + byte] = v;
        }
    }
    Some(out)
}

fn drawn(says: &Says, b: &[u8]) -> Option<DynamicImage> {
    let (w, h) = says.size;
    if says.parts == 3 {
        if says.bits != 8 || b.len() < w * h * 3 {
            return None;
        }
        let rgb = (0..w * h).flat_map(|n| {
            let p = [0, 1, 2].map(|k| {
                if says.planes {
                    b[k * w * h + n]
                } else {
                    b[n * 3 + k]
                }
            });
            if says.ybr { of_ybr(p) } else { p }
        });
        let out = RgbImage::from_raw(w as u32, h as u32, rgb.collect())?;
        return Some(DynamicImage::ImageRgb8(out));
    }
    let wide = says.bits / 8;
    if b.len() < w * h * wide {
        return None;
    }
    let stored = if (1..=says.bits).contains(&says.stored) {
        says.stored
    } else {
        says.bits
    };
    let (slope, start) = says.slope.unwrap_or((1.0, 0.0));
    let value = |n: usize| -> f64 {
        let raw = match wide {
            1 => u16::from(b[n]),
            _ => u16::from_le_bytes([b[n * 2], b[n * 2 + 1]]),
        };
        let shift = 16 - stored as u32;
        let v = if says.signed {
            f64::from((raw << shift) as i16 >> shift)
        } else {
            f64::from(raw << shift >> shift)
        };
        v * slope + start
    };
    let (low, high) = match says.window {
        Some((centre, width)) if width >= 1.0 => (centre - width / 2.0, centre + width / 2.0),
        // Without one, from the darkest of it to the brightest.
        _ => (0..w * h)
            .map(value)
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v))),
    };
    let span = (high - low).max(1e-9);
    let grey = (0..w * h).map(|n| {
        let v = ((value(n) - low) / span * 255.0).clamp(0.0, 255.0) as u8;
        if says.inverted { 255 - v } else { v }
    });
    let out = GrayImage::from_raw(w as u32, h as u32, grey.collect())?;
    Some(DynamicImage::ImageLuma8(out))
}

/// Brightness and two differences as red, green and blue.
fn of_ybr([y, b, r]: [u8; 3]) -> [u8; 3] {
    let (y, b, r) = (f32::from(y), f32::from(b) - 128.0, f32::from(r) - 128.0);
    [
        y + 1.402 * r,
        y - 0.344_14 * b - 0.714_14 * r,
        y + 1.772 * b,
    ]
    .map(|v| v.round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(out: &mut Vec<u8>, tag: (u16, u16), kind: &[u8; 2], v: &[u8]) {
        out.extend(tag.0.to_le_bytes());
        out.extend(tag.1.to_le_bytes());
        out.extend(kind);
        if matches!(kind, b"OW" | b"OB" | b"SQ") {
            out.extend([0, 0]);
            out.extend((v.len() as u32).to_le_bytes());
        } else {
            out.extend((v.len() as u16).to_le_bytes());
        }
        out.extend(v);
    }

    /// Two by one, of sixteen bits, twelve of them kept.
    fn file(syntax: &[u8], more: &[((u16, u16), &[u8; 2], &[u8])], pixels: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b.extend(b"DICM");
        element(&mut b, (2, 0x10), b"UI", syntax);
        // A list of no length, with another in it, is passed over.
        b.extend([8, 0, 0x40, 0x11, b'S', b'Q', 0, 0, 255, 255, 255, 255]);
        b.extend([0xfe, 0xff, 0, 0xe0, 255, 255, 255, 255]);
        element(&mut b, (8, 0x60), b"CS", b"MR");
        b.extend([0xfe, 0xff, 0x0d, 0xe0, 0, 0, 0, 0]);
        b.extend([0xfe, 0xff, 0xdd, 0xe0, 0, 0, 0, 0]);
        element(&mut b, (0x28, 0x10), b"US", &[1, 0]);
        element(&mut b, (0x28, 0x11), b"US", &[2, 0]);
        element(&mut b, (0x28, 0x100), b"US", &[16, 0]);
        element(&mut b, (0x28, 0x101), b"US", &[12, 0]);
        for (tag, kind, v) in more {
            element(&mut b, *tag, kind, v);
        }
        b.extend(pixels);
        b
    }

    fn plain(v: [u16; 2]) -> Vec<u8> {
        let mut out = Vec::new();
        let bytes: Vec<u8> = v.into_iter().flat_map(u16::to_le_bytes).collect();
        element(&mut out, (0x7fe0, 0x10), b"OW", &bytes);
        out
    }

    fn greys(b: &[u8]) -> Vec<u8> {
        draw(b, 64).unwrap().to_luma8().into_raw()
    }

    const LITTLE: &[u8] = b"1.2.840.10008.1.2.1\0";

    #[test]
    fn greys_are_by_the_window_or_from_darkest_to_brightest() {
        assert_eq!(greys(&file(LITTLE, &[], &plain([100, 300]))), [0, 255]);
        let window: &[((u16, u16), &[u8; 2], &[u8])] = &[
            ((0x28, 0x1050), b"DS", b"100\\40"),
            ((0x28, 0x1051), b"DS", b"200 "),
        ];
        assert_eq!(greys(&file(LITTLE, window, &plain([100, 300]))), [127, 255]);
        let dark: &[((u16, u16), &[u8; 2], &[u8])] = &[((0x28, 4), b"CS", b"MONOCHROME1 ")];
        assert_eq!(greys(&file(LITTLE, dark, &plain([100, 300]))), [255, 0]);
        // Twelve bits with a sign: 0xfff is one below nothing.
        let signed: &[((u16, u16), &[u8; 2], &[u8])] = &[((0x28, 0x103), b"US", &[1, 0])];
        assert_eq!(greys(&file(LITTLE, signed, &plain([0xfff, 1]))), [0, 255]);
    }

    #[test]
    fn runs_are_unpacked_a_byte_of_each_at_a_time() {
        let mut runs = vec![0u8; 64];
        runs[0] = 2;
        runs[4] = 64;
        runs[8] = 66;
        // The high bytes, one twice; then the low ones as they are.
        runs.extend([255, 1, 1, 0, 200]);
        let mut b = vec![0xe0, 0x7f, 0x10, 0, b'O', b'B', 0, 0, 255, 255, 255, 255];
        b.extend([0xfe, 0xff, 0, 0xe0, 0, 0, 0, 0]);
        b.extend([0xfe, 0xff, 0, 0xe0, runs.len() as u8, 0, 0, 0]);
        b.extend(&runs);
        let b = file(b"1.2.840.10008.1.2.5\0", &[], &b);
        assert_eq!(greys(&b), [0, 255]);
        assert!(draw(&b[..200], 64).is_none());
    }
}
