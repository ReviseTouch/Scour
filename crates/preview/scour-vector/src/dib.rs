//! A device-independent bitmap, as a metafile records one: its header, its
//! colours, its rows — bottom first unless its height says otherwise,
//! perhaps run-length coded — made a PNG an SVG can carry. A JPEG or a PNG
//! a DIB only wraps is carried as it is.

use std::fmt::Write as _;

use crate::Le;

/// The largest side read, and the most pixels.
const MOST_SIDE: u32 = 32_768;
const MOST_PIXELS: u64 = 64 << 20;

/// A picture ready for `<image>`: its size in pixels and its `data:` URL.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub href: String,
}

/// How a bitmap is read, beyond its own bytes.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Options<'a> {
    /// The part of it drawn: x, y, width, height, y from its top.
    pub part: Option<[i64; 4]>,
    /// A colour that is not drawn: `TransparentBlt`'s.
    pub key: Option<[u8; 3]>,
    /// Its fourth byte is alpha, premultiplied: `AlphaBlend`'s.
    pub alpha: bool,
    /// The palette selected where it is drawn, for colours that are
    /// indexes into it.
    pub palette: &'a [[u8; 3]],
}

/// The colour a raster operation leaves the page as it was under: white
/// for an AND, black for an OR. Two such blits are how GDI drew a picture
/// with holes — a mask ANDed, then the picture ORed — and a blend cannot be
/// trusted to see the page under it, so the colour is not drawn instead.
pub(crate) fn rop_key(rop: u32) -> Option<[u8; 3]> {
    match (rop >> 16) & 0xff {
        0x88 => Some([255, 255, 255]),
        0xEE => Some([0, 0, 0]),
        _ => None,
    }
}

/// `bmi` the header and colours, `bits` the rows; `usage` 1 when the
/// colours are indexes into the selected palette, grey when there is none.
pub(crate) fn picture(bmi: &[u8], bits: &[u8], usage: u32, opts: &Options) -> Option<Picture> {
    match decode(bmi, bits, usage, opts)? {
        Decoded::Wrapped(p) => Some(p),
        Decoded::Pixels(px) => finish(px, opts),
    }
}

/// `MaskBlt`'s: a bitmap shown only where its monochrome mask is set.
pub(crate) fn masked(
    bmi: &[u8],
    bits: &[u8],
    usage: u32,
    mbmi: &[u8],
    mbits: &[u8],
) -> Option<Picture> {
    let opts = Options::default();
    let Decoded::Pixels(mut px) = decode(bmi, bits, usage, &opts)? else {
        return picture(bmi, bits, usage, &opts);
    };
    if let Some(Decoded::Pixels(mask)) = decode(mbmi, mbits, 0, &opts)
        && (mask.w, mask.h) == (px.w, px.h)
    {
        for (p, m) in px.rgba.chunks_mut(4).zip(mask.rgba.chunks(4)) {
            if m[..3] == [0, 0, 0] {
                p[3] = 0;
            }
        }
    }
    finish(px, &opts)
}

/// A bitmap's pixels, top row first, and whether its rows lay bottom first.
struct Pixels {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
    top_down: bool,
}

enum Decoded {
    Pixels(Pixels),
    Wrapped(Picture),
}

fn decode(bmi: &[u8], bits: &[u8], usage: u32, opts: &Options) -> Option<Decoded> {
    let head = bmi.u32_at(0) as usize;
    let (width, height, bpp, compression, used, top_down) = if head == 12 {
        (
            u32::from(bmi.u16_at(4)),
            u32::from(bmi.u16_at(6)),
            bmi.u16_at(10),
            0,
            0,
            false,
        )
    } else if head >= 40 {
        let h = bmi.i32_at(8);
        (
            bmi.i32_at(4).unsigned_abs(),
            h.unsigned_abs(),
            bmi.u16_at(14),
            bmi.u32_at(16),
            bmi.u32_at(32),
            h < 0,
        )
    } else {
        return None;
    };
    if width == 0 || height == 0 || width > MOST_SIDE || height > MOST_SIDE {
        return None;
    }
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return None;
    }
    match compression {
        4 => return wrapped(width, height, "image/jpeg", bits).map(Decoded::Wrapped),
        5 => return wrapped(width, height, "image/png", bits).map(Decoded::Wrapped),
        _ => {}
    }
    // BI_BITFIELDS: the three masks follow a 40-byte header, where a longer
    // header holds them — at the same place either way.
    let masks_after = if compression == 3 && head == 40 {
        12
    } else {
        0
    };
    let masks = (compression == 3 || compression == 6).then(|| {
        let alpha = if head >= 56 { bmi.u32_at(52) } else { 0 };
        [bmi.u32_at(40), bmi.u32_at(44), bmi.u32_at(48), alpha]
    });
    let entries = if used > 0 {
        used.min(256) as usize
    } else if bpp <= 8 {
        1usize << bpp
    } else {
        0
    };
    let table = head + masks_after;
    let palette: Vec<[u8; 3]> = (0..entries)
        .map(|i| {
            if usage == 1 {
                let index = bmi.u16_at(table + i * 2);
                let g = (index & 0xff) as u8;
                opts.palette
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or([g, g, g])
            } else if head == 12 {
                let at = table + i * 3;
                [bmi.u8_at(at + 2), bmi.u8_at(at + 1), bmi.u8_at(at)]
            } else {
                let at = table + i * 4;
                [bmi.u8_at(at + 2), bmi.u8_at(at + 1), bmi.u8_at(at)]
            }
        })
        .collect();
    let w = width as usize;
    let h = height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    // Rows as they lie in the file, the first a bottom one unless the
    // height said otherwise.
    let row_of = |stored: usize| if top_down { stored } else { h - 1 - stored };
    match (compression, bpp) {
        (1, 8) | (2, 4) => {
            let indexes = rle(bits, w, h, bpp == 4);
            for (stored, row) in indexes.chunks(w).enumerate() {
                let y = h - 1 - stored;
                for (x, &i) in row.iter().enumerate() {
                    if let Some(&c) = palette.get(usize::from(i)) {
                        put(&mut rgba, (y * w + x) * 4, c, 255);
                    }
                }
            }
        }
        (0 | 3 | 6, 1 | 2 | 4 | 8 | 16 | 24 | 32) => {
            let stride = (w * usize::from(bpp)).div_ceil(32) * 4;
            for stored in 0..h {
                let Some(row) = bits.get(stored * stride..(stored + 1) * stride) else {
                    break;
                };
                let y = row_of(stored);
                for x in 0..w {
                    let at = (y * w + x) * 4;
                    match bpp {
                        1 | 2 | 4 | 8 => {
                            let bit = x * usize::from(bpp);
                            let byte = row[bit / 8];
                            let shift = 8 - usize::from(bpp) - bit % 8;
                            let i = (byte >> shift) & ((1u16 << bpp) - 1) as u8;
                            if let Some(&c) = palette.get(usize::from(i)) {
                                put(&mut rgba, at, c, 255);
                            }
                        }
                        16 => {
                            let v = u32::from(u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]));
                            let [r, g, b, _] = masks.unwrap_or([0x7c00, 0x03e0, 0x001f, 0]);
                            put(&mut rgba, at, [field(v, r), field(v, g), field(v, b)], 255);
                        }
                        24 => {
                            let p = &row[x * 3..x * 3 + 3];
                            put(&mut rgba, at, [p[2], p[1], p[0]], 255);
                        }
                        _ => {
                            let p = &row[x * 4..x * 4 + 4];
                            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                            match masks {
                                Some([r, g, b, a]) => {
                                    let alpha = if a != 0 && opts.alpha {
                                        field(v, a)
                                    } else {
                                        255
                                    };
                                    put(
                                        &mut rgba,
                                        at,
                                        [field(v, r), field(v, g), field(v, b)],
                                        alpha,
                                    );
                                }
                                None => {
                                    let alpha = if opts.alpha { p[3] } else { 255 };
                                    put(&mut rgba, at, [p[2], p[1], p[0]], alpha);
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => return None,
    }
    if opts.alpha {
        // Premultiplied, as AlphaBlend takes it; and a picture whose every
        // alpha is zero kept none.
        if rgba.chunks(4).all(|p| p[3] == 0) {
            rgba.chunks_mut(4).for_each(|p| p[3] = 255);
        } else {
            for p in rgba.chunks_mut(4) {
                let a = u16::from(p[3]);
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
    }
    Some(Decoded::Pixels(Pixels {
        w,
        h,
        rgba,
        top_down,
    }))
}

/// The part drawn, its key colour taken out, as a PNG.
fn finish(px: Pixels, opts: &Options) -> Option<Picture> {
    let Pixels {
        w,
        h,
        mut rgba,
        top_down,
    } = px;
    if let Some(key) = opts.key {
        for p in rgba.chunks_mut(4) {
            if p[..3] == key {
                p[3] = 0;
            }
        }
    }
    let (w, h, rgba) = match opts.part {
        Some([x, y, pw, ph]) if (x, y, pw, ph) != (0, 0, w as i64, h as i64) => {
            let y = if top_down { y } else { h as i64 - (y + ph) };
            let x0 = x.clamp(0, w as i64) as usize;
            let y0 = y.clamp(0, h as i64) as usize;
            let x1 = (x + pw).clamp(0, w as i64) as usize;
            let y1 = (y + ph).clamp(0, h as i64) as usize;
            if x1 <= x0 || y1 <= y0 {
                return None;
            }
            let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
            for row in y0..y1 {
                out.extend_from_slice(&rgba[(row * w + x0) * 4..(row * w + x1) * 4]);
            }
            (x1 - x0, y1 - y0, out)
        }
        _ => (w, h, rgba),
    };
    let png = encode(w as u32, h as u32, &rgba)?;
    Some(Picture {
        width: w as u32,
        height: h as u32,
        href: data_url("image/png", &png),
    })
}

/// A WMF's device-dependent bitmap: a header of ten bytes, then rows top
/// first, each `width_bytes` long. A one-bit one is drawn in the text colour
/// where its bit is clear and the background's where it is set; deeper
/// ones are blue, green, red.
pub(crate) fn bitmap16(b: &[u8], ink: [u8; 3], paper: [u8; 3], opts: &Options) -> Option<Picture> {
    let (w, h) = (b.i16_at(2), b.i16_at(4));
    let stride = usize::try_from(b.i16_at(6)).ok()?;
    let bpp = usize::from(b.u8_at(9));
    if w <= 0 || h <= 0 || b.u8_at(8) != 1 || stride == 0 {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    if !matches!(bpp, 1 | 8 | 16 | 24 | 32) || stride * 8 < w * bpp || (w * h) as u64 > MOST_PIXELS
    {
        return None;
    }
    let bits = b.get(10..)?;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let Some(row) = bits.get(y * stride..(y + 1) * stride) else {
            break;
        };
        for x in 0..w {
            let c = match bpp {
                1 => {
                    if row[x / 8] & (0x80 >> (x % 8)) == 0 {
                        ink
                    } else {
                        paper
                    }
                }
                8 => [row[x]; 3],
                16 => {
                    let v = u32::from(u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]));
                    [field(v, 0x7c00), field(v, 0x03e0), field(v, 0x001f)]
                }
                _ => {
                    let at = x * bpp / 8;
                    [row[at + 2], row[at + 1], row[at]]
                }
            };
            put(&mut rgba, (y * w + x) * 4, c, 255);
        }
    }
    finish(
        Pixels {
            w,
            h,
            rgba,
            top_down: true,
        },
        opts,
    )
}

/// A JPEG or PNG a DIB wraps, carried as it is.
fn wrapped(width: u32, height: u32, mime: &str, bytes: &[u8]) -> Option<Picture> {
    (!bytes.is_empty()).then(|| Picture {
        width,
        height,
        href: data_url(mime, bytes),
    })
}

fn put(rgba: &mut [u8], at: usize, c: [u8; 3], a: u8) {
    rgba[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
}

/// The bits `mask` covers, as eight.
fn field(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let raw = (v & mask) >> shift;
    ((u64::from(raw) * 255 + u64::from(max) / 2) / u64::from(max)) as u8
}

/// RLE8 or RLE4 rows, bottom first, as palette indexes.
fn rle(bits: &[u8], w: usize, h: usize, four: bool) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    let (mut x, mut y) = (0usize, 0usize);
    let mut i = 0;
    let mut set = |x: usize, y: usize, v: u8| {
        if x < w && y < h {
            out[y * w + x] = v;
        }
    };
    while i + 1 < bits.len() && y < h {
        let (n, v) = (usize::from(bits[i]), bits[i + 1]);
        i += 2;
        if n > 0 {
            for k in 0..n {
                let c = if four {
                    if k % 2 == 0 { v >> 4 } else { v & 0x0f }
                } else {
                    v
                };
                set(x, y, c);
                x += 1;
            }
            continue;
        }
        match v {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                x += usize::from(bits.get(i).copied().unwrap_or(0));
                y += usize::from(bits.get(i + 1).copied().unwrap_or(0));
                i += 2;
            }
            n => {
                let n = usize::from(n);
                let bytes = if four { n.div_ceil(2) } else { n };
                for k in 0..n {
                    let byte = bits
                        .get(i + if four { k / 2 } else { k })
                        .copied()
                        .unwrap_or(0);
                    let c = if four {
                        if k % 2 == 0 { byte >> 4 } else { byte & 0x0f }
                    } else {
                        byte
                    };
                    set(x, y, c);
                    x += 1;
                }
                i += bytes + bytes % 2;
            }
        }
    }
    out
}

pub(crate) fn encode(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut wr = enc.write_header().ok()?;
    wr.write_image_data(rgba).ok()?;
    wr.finish().ok()?;
    Some(out)
}

pub(crate) fn data_url(mime: &str, bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 32);
    let _ = write!(out, "data:{mime};base64,");
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A DIB packed as one block — header, colours, rows — split where the
/// rows start, as a WMF's records hold one.
pub(crate) fn split(packed: &[u8], usage: u32) -> Option<(&[u8], &[u8])> {
    let head = packed.u32_at(0) as usize;
    let (bpp, compression, used) = if head == 12 {
        (packed.u16_at(10), 0, 0)
    } else if head >= 40 {
        (packed.u16_at(14), packed.u32_at(16), packed.u32_at(32))
    } else {
        return None;
    };
    let entries = if used > 0 {
        used.min(256) as usize
    } else if bpp <= 8 {
        1usize << bpp
    } else {
        0
    };
    let each = if usage == 1 {
        2
    } else if head == 12 {
        3
    } else {
        4
    };
    let masks = if compression == 3 && head == 40 {
        12
    } else {
        0
    };
    let at = head + masks + entries * each;
    (at <= packed.len()).then(|| packed.split_at(at))
}
