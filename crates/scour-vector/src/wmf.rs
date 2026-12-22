//! A Windows Metafile, record by record (MS-WMF): Windows 3's 16-bit
//! recording, with no device and no size of its own but what Aldus'
//! placeable header adds — a box in its own units and how many of them
//! make an inch. Its window is stretched over that box; a file without one
//! is the box its first window is.

use std::rc::Rc;

use crate::dib::{self, Options};
use crate::gdi::{self, Arc, BLACK, Brush, Font, Object, Pen, Player, Rgb, Space};
use crate::{Drawing, Le};

const MOST_RECORDS: usize = 4 << 20;
const MOST_POINTS: usize = 1 << 20;

/// What the picture is shown as, before a record is played.
struct Frame {
    org: (f64, f64),
    ext: (f64, f64),
    /// Its units to an inch, where the placeable header says.
    inch: Option<f64>,
}

pub(crate) fn draw(b: &[u8]) -> Option<Drawing> {
    let placeable = b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]);
    let at = if placeable { 22 } else { 0 };
    let header_words = usize::from(b.u16_at(at + 2)).max(9);
    let first = at + header_words * 2;
    let frame = if placeable {
        let (l, t, r, bt) = (
            f64::from(b.i16_at(6)),
            f64::from(b.i16_at(8)),
            f64::from(b.i16_at(10)),
            f64::from(b.i16_at(12)),
        );
        let inch = f64::from(b.u16_at(14));
        (r != l && bt != t).then_some(Frame {
            org: (l, t),
            ext: (r - l, bt - t),
            inch: (inch > 0.0).then_some(inch),
        })
    } else {
        None
    }
    .or_else(|| first_window(b, first));
    let (space, hair) = match &frame {
        Some(f) => {
            let size = (f.ext.0.abs(), f.ext.1.abs());
            let hair = match f.inch {
                Some(inch) => inch / 96.0,
                None => size.0.max(size.1) / 1000.0,
            };
            (Space::Frame { frame: size }, hair.max(1e-6))
        }
        None => (Space::Frame { frame: (1.0, 1.0) }, 1.0),
    };
    let mut p = Player::new(space, hair);
    if let Some(f) = &frame {
        p.dc.win_org = f.org;
        p.dc.win_ext = f.ext;
    }
    let mut off = first;
    let mut played = 0usize;
    while off + 6 <= b.len() && played < MOST_RECORDS && !p.svg.full {
        let words = b.u32_at(off) as usize;
        let func = b.u16_at(off + 4);
        if func == 0 || words < 3 {
            break;
        }
        let end = off.saturating_add(words.saturating_mul(2)).min(b.len());
        record(&mut p, func, words, &b[off + 6..end]);
        off = off.saturating_add(words.saturating_mul(2));
        played += 1;
    }
    if !p.svg.drawn {
        return None;
    }
    let (view, size) = match &frame {
        Some(f) => {
            let (w, h) = (f.ext.0.abs(), f.ext.1.abs());
            let size = match f.inch {
                Some(inch) => (w / inch * 96.0, h / inch * 96.0),
                None => fit(w, h),
            };
            ([0.0, 0.0, w, h], size)
        }
        None => {
            let r = p.svg.reach;
            if !r.is_some() {
                return None;
            }
            let (w, h) = ((r.x1 - r.x0).max(1.0), (r.y1 - r.y0).max(1.0));
            ([r.x0, r.y0, w, h], fit(w, h))
        }
    };
    let size = (size.0.clamp(1.0, 1e5), size.1.clamp(1.0, 1e5));
    Some(Drawing {
        width: size.0,
        height: size.1,
        svg: p.svg.finish(view, size),
    })
}

/// A size in no known unit, made one a screen shows: as it is, or no more
/// than 1,024 pixels on its longer side.
fn fit(w: f64, h: f64) -> (f64, f64) {
    let k = (1024.0 / w.max(h)).min(1.0);
    (w * k, h * k)
}

/// The window the records set before they draw anything.
fn first_window(b: &[u8], mut off: usize) -> Option<Frame> {
    let (mut org, mut ext) = ((0.0, 0.0), None);
    for _ in 0..4096 {
        if off + 6 > b.len() {
            break;
        }
        let words = b.u32_at(off) as usize;
        let func = b.u16_at(off + 4);
        if func == 0 || words < 3 {
            break;
        }
        let y = f64::from(b.i16_at(off + 6));
        let x = f64::from(b.i16_at(off + 8));
        match func {
            0x020B => org = (x, y),
            0x020C if x != 0.0 && y != 0.0 => ext = Some((x, y)),
            // Drawing, or a picture, starts: the window is what it was.
            0x0213 | 0x0324 | 0x0325 | 0x0538 | 0x041B | 0x0418 | 0x061C | 0x0817 | 0x081A
            | 0x0830 | 0x0521 | 0x0A32 | 0x0940 | 0x0B41 | 0x0F43 | 0x061D => break,
            _ => {}
        }
        off = off.saturating_add(words.saturating_mul(2));
    }
    ext.map(|ext| Frame {
        org,
        ext,
        inch: None,
    })
}

/// A `COLORREF`, which may name a place in the selected palette.
fn colour(p: &Player, r: &[u8], at: usize) -> Rgb {
    p.colorref(r.u32_at(at))
}

fn points(r: &[u8], at: usize, n: usize) -> Vec<(f64, f64)> {
    let room = r.len().saturating_sub(at) / 4;
    (0..n.min(room).min(MOST_POINTS))
        .map(|i| {
            (
                f64::from(r.i16_at(at + i * 4)),
                f64::from(r.i16_at(at + i * 4 + 2)),
            )
        })
        .collect()
}

/// A region object's rectangles: its scans, each a band of left and right
/// edges between a top and a bottom.
fn region(r: &[u8]) -> Vec<[f64; 4]> {
    let scans = usize::from(r.u16_at(10));
    let mut at = 22;
    let mut out = Vec::new();
    for _ in 0..scans.min(MOST_POINTS) {
        let count = usize::from(r.u16_at(at));
        let (top, bottom) = (f64::from(r.u16_at(at + 2)), f64::from(r.u16_at(at + 4)));
        for k in 0..count / 2 {
            let o = at + 6 + k * 4;
            if o + 4 > r.len() {
                return out;
            }
            out.push([
                f64::from(r.u16_at(o)),
                top,
                f64::from(r.u16_at(o + 2)),
                bottom,
            ]);
        }
        at += 6 + count * 2 + 2;
        if at >= r.len() {
            break;
        }
    }
    out
}

fn brush_of(p: &Player, slot: usize) -> Brush {
    match p.object(slot) {
        Some(Object::Brush(b)) => b,
        _ => Brush::Solid(BLACK),
    }
}

fn record(p: &mut Player, func: u16, words: usize, r: &[u8]) {
    let w = |i: usize| f64::from(r.i16_at(i * 2));
    let uw = |i: usize| r.u16_at(i * 2);
    match func {
        0x0102 => p.dc.bk_opaque = uw(0) == 2,
        0x0103 => p.dc.map_mode = u32::from(uw(0)),
        0x0106 => p.dc.evenodd = uw(0) == 1,
        0x0201 => p.dc.bk_color = colour(p, r, 0),
        0x0209 => p.dc.text_color = colour(p, r, 0),
        0x012E => p.dc.text_align = u32::from(uw(0)),
        0x020B => p.dc.win_org = (w(1), w(0)),
        0x020C => {
            if w(1) != 0.0 && w(0) != 0.0 {
                p.dc.win_ext = (w(1), w(0));
            }
        }
        0x020F => p.dc.win_org = (p.dc.win_org.0 + w(1), p.dc.win_org.1 + w(0)),
        0x0410 => {
            let (yd, yn, xd, xn) = (w(0), w(1), w(2), w(3));
            if xd != 0.0 && yd != 0.0 && xn != 0.0 && yn != 0.0 {
                p.dc.win_ext = (p.dc.win_ext.0 * xn / xd, p.dc.win_ext.1 * yn / yd);
            }
        }
        0x001E => p.save(),
        0x0127 => p.restore(i32::from(r.i16_at(0))),
        0x0214 => p.move_to(w(1), w(0)),
        0x0213 => p.line_to(w(1), w(0)),
        0x0324 | 0x0325 => {
            let pts = points(r, 2, usize::from(uw(0)));
            if func == 0x0324 {
                p.polygon(&pts);
            } else {
                p.polyline(&pts);
            }
        }
        0x0538 => {
            let n = usize::from(uw(0));
            let counts: Vec<usize> = (0..n).map(|i| usize::from(uw(1 + i))).collect();
            let total = counts.iter().sum();
            let all = points(r, 2 + n * 2, total);
            let mut polys = Vec::with_capacity(n);
            let mut from = 0usize;
            for c in counts {
                let to = (from + c).min(all.len());
                polys.push(all[from..to].to_vec());
                from = to;
            }
            p.poly_polygon(&polys);
        }
        0x041B => p.rectangle(w(3), w(2), w(1), w(0)),
        0x0418 => p.ellipse(w(3), w(2), w(1), w(0)),
        0x061C => p.round_rect(w(5), w(4), w(3), w(2), w(1), w(0)),
        0x0817 | 0x081A | 0x0830 => {
            let kind = match func {
                0x0817 => Arc::Open,
                0x081A => Arc::Pie,
                _ => Arc::Chord,
            };
            p.arc(kind, [w(7), w(6), w(5), w(4)], (w(3), w(2)), (w(1), w(0)));
        }
        0x041F => p.set_pixel(w(3), w(2), colour(p, r, 0)),
        0x0521 => {
            let n = usize::from(uw(0));
            let bytes = r.get(2..(2 + n).min(r.len())).unwrap_or(&[]);
            let at = (2 + n).div_ceil(2);
            let text = gdi::decode(bytes, p.dc.font.charset);
            p.text(w(at + 1), w(at), &text, None, 0, None);
        }
        0x0A32 => ext_text(p, r),
        0x02FA => {
            let pen = Pen {
                style: u32::from(uw(0)),
                width: w(1).abs(),
                color: colour(p, r, 6),
                dashes: Vec::new(),
            };
            p.add_object(Object::Pen(pen));
        }
        0x02FC => {
            let b = match uw(0) {
                1 => Brush::Null,
                2 => Brush::Hatch(u32::from(uw(3)), colour(p, r, 2)),
                0 => Brush::Solid(colour(p, r, 2)),
                _ => Brush::Solid([128, 128, 128]),
            };
            p.add_object(Object::Brush(b));
        }
        0x02FB => {
            let charset = r.u8_at(13);
            let face: Vec<u8> = r
                .get(18..(18 + 32).min(r.len()))
                .unwrap_or(&[])
                .iter()
                .copied()
                .take_while(|&c| c != 0)
                .collect();
            let font = Font {
                height: w(0),
                escapement: w(2),
                weight: u32::from(uw(4)),
                italic: r.u8_at(10) != 0,
                underline: r.u8_at(11) != 0,
                strike: r.u8_at(12) != 0,
                charset,
                family: r.u8_at(17),
                face: gdi::decode(&face, charset),
            };
            p.add_object(Object::Font(font));
        }
        0x0142 => {
            let usage = u32::from(uw(1));
            let picture = r
                .get(4..)
                .and_then(|d| dib::split(d, usage))
                .and_then(|(bmi, bits)| {
                    let opts = Options {
                        palette: &p.palette,
                        ..Options::default()
                    };
                    dib::picture(bmi, bits, usage, &opts)
                });
            let b = match picture {
                Some(pic) => Brush::Pattern(Rc::new(pic)),
                None => Brush::Solid([128, 128, 128]),
            };
            p.add_object(Object::Brush(b));
        }
        0x01F9 => p.add_object(Object::Brush(Brush::Solid([128, 128, 128]))),
        0x00F7 => p.add_object(Object::Palette(palette_entries(r, 4, usize::from(uw(1))))),
        0x0234 => p.select_palette(usize::from(uw(0))),
        0x0037 => p.set_palette_entries(
            None,
            usize::from(uw(0)),
            &palette_entries(r, 4, usize::from(uw(1))),
        ),
        0x06FF => p.add_object(Object::Region(region(r))),
        0x012D => {
            if let Some(o) = p.object(usize::from(uw(0))) {
                p.select(o);
            }
        }
        0x01F0 => p.delete_object(usize::from(uw(0))),
        0x012C => match p.object(usize::from(uw(0))) {
            Some(Object::Region(rects)) => p.select(Object::Region(rects)),
            _ => p.reset_clip(),
        },
        0x0416 => p.intersect_clip(w(3), w(2), w(1), w(0)),
        0x0415 => p.exclude_clip(w(3), w(2), w(1), w(0)),
        0x0228 | 0x0429 | 0x012B => {
            let Some(Object::Region(rects)) = p.object(usize::from(uw(0))) else {
                return;
            };
            let b = if func == 0x012B {
                p.dc.brush.clone()
            } else {
                brush_of(p, usize::from(uw(1)))
            };
            p.fill_region(&rects, true, &b, func == 0x0429);
        }
        0x061D => p.pat_blt(w(5), w(4), w(3), w(2), r.u32_at(0)),
        0x0940 | 0x0922 => {
            let rop = r.u32_at(0);
            // With no bitmap the record has a reserved word, and is as long
            // as its function's high byte says, plus three.
            if words == usize::from(func >> 8) + 3 {
                p.pat_blt(w(8), w(7), w(6), w(5), rop);
            } else {
                let opts = Options {
                    part: Some([w(3) as i64, w(2) as i64, w(5) as i64, w(4) as i64]),
                    ..Options::default()
                };
                let dest = (w(7), w(6), w(5), w(4));
                if func == 0x0940 {
                    packed(p, r.get(16..), 0, dest, rop, &opts);
                } else {
                    device(p, r.get(16..), dest, rop, &opts);
                }
            }
        }
        0x0B41 | 0x0B23 => {
            let rop = r.u32_at(0);
            if words == usize::from(func >> 8) + 3 {
                p.pat_blt(w(10), w(9), w(8), w(7), rop);
            } else {
                let opts = Options {
                    part: Some([w(5) as i64, w(4) as i64, w(3) as i64, w(2) as i64]),
                    ..Options::default()
                };
                let dest = (w(9), w(8), w(7), w(6));
                if func == 0x0B41 {
                    packed(p, r.get(20..), 0, dest, rop, &opts);
                } else {
                    device(p, r.get(20..), dest, rop, &opts);
                }
            }
        }
        0x0F43 => {
            let opts = Options {
                part: Some([w(6) as i64, w(5) as i64, w(4) as i64, w(3) as i64]),
                ..Options::default()
            };
            let usage = u32::from(uw(2));
            packed(
                p,
                r.get(22..),
                usage,
                (w(10), w(9), w(8), w(7)),
                r.u32_at(0),
                &opts,
            );
        }
        0x0D33 => {
            let usage = u32::from(uw(0));
            let opts = Options {
                part: Some([w(4) as i64, w(3) as i64, w(6) as i64, w(5) as i64]),
                ..Options::default()
            };
            packed(
                p,
                r.get(18..),
                usage,
                (w(8), w(7), w(6), w(5)),
                0x00CC_0020,
                &opts,
            );
        }
        _ => {}
    }
}

/// A packed DIB drawn over a destination: x, y, width, height.
fn packed(
    p: &mut Player,
    d: Option<&[u8]>,
    usage: u32,
    dest: (f64, f64, f64, f64),
    rop: u32,
    opts: &Options,
) {
    let opts = Options {
        palette: &p.palette,
        key: opts.key.or(dib::rop_key(rop)),
        ..*opts
    };
    let picture = d
        .and_then(|d| dib::split(d, usage))
        .and_then(|(bmi, bits)| dib::picture(bmi, bits, usage, &opts));
    if let Some(pic) = picture {
        p.image(dest.0, dest.1, dest.2, dest.3, &pic, rop, 1.0);
    }
}

/// An old bitmap, the device's own, drawn over a destination.
fn device(p: &mut Player, d: Option<&[u8]>, dest: (f64, f64, f64, f64), rop: u32, opts: &Options) {
    let opts = Options {
        key: opts.key.or(dib::rop_key(rop)),
        ..*opts
    };
    let picture = d.and_then(|d| dib::bitmap16(d, p.dc.text_color, p.dc.bk_color, &opts));
    if let Some(pic) = picture {
        p.image(dest.0, dest.1, dest.2, dest.3, &pic, rop, 1.0);
    }
}

/// `n` palette entries from `at`: red, green, blue and a flag.
fn palette_entries(r: &[u8], at: usize, n: usize) -> Vec<Rgb> {
    let room = r.len().saturating_sub(at) / 4;
    (0..n.min(room).min(256))
        .map(|i| {
            [
                r.u8_at(at + i * 4),
                r.u8_at(at + i * 4 + 1),
                r.u8_at(at + i * 4 + 2),
            ]
        })
        .collect()
}

fn ext_text(p: &mut Player, r: &[u8]) {
    let (y, x) = (f64::from(r.i16_at(0)), f64::from(r.i16_at(2)));
    let n = usize::from(r.u16_at(4));
    let options = u32::from(r.u16_at(6));
    let (rect, at) = if options & 0x6 != 0 {
        (
            Some([
                f64::from(r.i16_at(8)),
                f64::from(r.i16_at(10)),
                f64::from(r.i16_at(12)),
                f64::from(r.i16_at(14)),
            ]),
            16,
        )
    } else {
        (None, 8)
    };
    let bytes = r.get(at..(at + n).min(r.len())).unwrap_or(&[]);
    let text = gdi::decode(bytes, p.dc.font.charset);
    let dx_at = at + n + n % 2;
    let dx: Vec<f64> = (0..n)
        .map_while(|i| {
            r.get(dx_at + i * 2..dx_at + i * 2 + 2)
                .map(|_| f64::from(r.i16_at(dx_at + i * 2)))
        })
        .collect();
    // A multi-byte code page has a step for each byte, and a character of
    // two bytes has two; the spacing is kept only where they line up.
    let fits = dx.len() == n && text.chars().count() == n;
    p.text(x, y, &text, fits.then_some(dx.as_slice()), options, rect);
}
