//! An Enhanced Metafile, record by record (MS-EMF): its header says how big
//! the picture is, in hundredths of a millimetre and in the pixels of the
//! device it was recorded against, and every record after it is one GDI
//! call, played through `gdi`.

use std::rc::Rc;

use crate::dib::{self, Options};
use crate::gdi::{Arc, BLACK, Brush, Font, Object, Pen, Player, Rgb, Space};
use crate::xform::Xform;
use crate::{Drawing, Le};

/// The most records played: past them the picture is what was drawn.
const MOST_RECORDS: usize = 4 << 20;
/// The most points in one record, and rectangles in one region.
const MOST_POINTS: usize = 4 << 20;

pub(crate) fn draw(b: &[u8]) -> Option<Drawing> {
    let header = b.u32_at(4) as usize;
    let bounds = rect(b, 8);
    let frame = rect(b, 24);
    let device = (f64::from(b.i32_at(72)), f64::from(b.i32_at(76)));
    let mm = (f64::from(b.i32_at(80)), f64::from(b.i32_at(84)));
    let micro = (f64::from(b.i32_at(100)), f64::from(b.i32_at(104)));
    // Micrometres where they say what the millimetres say, more finely: a
    // writer that put something else there is not believed.
    let fine = |um: f64, mm: f64| um > 0.0 && (um / 1000.0 - mm).abs() <= 1.0;
    let ppmm = if header >= 108
        && fine(micro.0, mm.0)
        && fine(micro.1, mm.1)
        && device.0 > 0.0
        && device.1 > 0.0
    {
        (device.0 * 1000.0 / micro.0, device.1 * 1000.0 / micro.1)
    } else if device.0 > 0.0 && device.1 > 0.0 && mm.0 > 0.0 && mm.1 > 0.0 {
        (device.0 / mm.0, device.1 / mm.1)
    } else {
        (96.0 / 25.4, 96.0 / 25.4)
    };
    let mut p = Player::new(Space::Device { ppmm }, 1.0);
    let mut at = 0usize;
    let mut played = 0usize;
    while at + 8 <= b.len() && played < MOST_RECORDS && !p.svg.full {
        let kind = b.u32_at(at);
        let size = b.u32_at(at + 4) as usize;
        if size < 8 || at + size > b.len() {
            break;
        }
        if kind == 14 {
            break;
        }
        record(&mut p, kind, &b[at..at + size]);
        at += size;
        played += 1;
    }
    // A file of EMF+ alone has nothing drawn by GDI.
    if !p.svg.drawn {
        return None;
    }
    let reach = p.svg.reach;
    let from_frame = (frame[2] > frame[0] && frame[3] > frame[1]).then(|| {
        [
            frame[0] * ppmm.0 / 100.0,
            frame[1] * ppmm.1 / 100.0,
            (frame[2] - frame[0]) * ppmm.0 / 100.0,
            (frame[3] - frame[1]) * ppmm.1 / 100.0,
        ]
    });
    let from_bounds = (bounds[2] > bounds[0] && bounds[3] > bounds[1]).then(|| {
        [
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0] + 1.0,
            bounds[3] - bounds[1] + 1.0,
        ]
    });
    let from_reach = reach.is_some().then(|| {
        [
            reach.x0,
            reach.y0,
            (reach.x1 - reach.x0).max(1.0),
            (reach.y1 - reach.y0).max(1.0),
        ]
    });
    // The frame, unless what was drawn is nowhere in it: a writer's frame
    // in the wrong units is not the picture's.
    let meets = |v: &[f64; 4]| {
        !reach.is_some()
            || (v[0] <= reach.x1
                && v[0] + v[2] >= reach.x0
                && v[1] <= reach.y1
                && v[1] + v[3] >= reach.y0)
    };
    let view = [from_frame, from_bounds, from_reach]
        .into_iter()
        .flatten()
        .find(|v| v.iter().all(|n| n.is_finite()) && meets(v))?;
    let size = (
        (view[2] / ppmm.0 / 25.4 * 96.0).clamp(1.0, 1e5),
        (view[3] / ppmm.1 / 25.4 * 96.0).clamp(1.0, 1e5),
    );
    Some(Drawing {
        width: size.0,
        height: size.1,
        svg: p.svg.finish(view, size),
    })
}

fn rect(r: &[u8], at: usize) -> [f64; 4] {
    [
        f64::from(r.i32_at(at)),
        f64::from(r.i32_at(at + 4)),
        f64::from(r.i32_at(at + 8)),
        f64::from(r.i32_at(at + 12)),
    ]
}

fn point(r: &[u8], at: usize) -> (f64, f64) {
    (f64::from(r.i32_at(at)), f64::from(r.i32_at(at + 4)))
}

/// A `COLORREF`, which may name a place in the selected palette.
fn colour(p: &Player, r: &[u8], at: usize) -> Rgb {
    p.colorref(r.u32_at(at))
}

/// `n` points from `at`, 32-bit or 16-bit, as many as the record holds.
fn points(r: &[u8], at: usize, n: usize, wide: bool) -> Vec<(f64, f64)> {
    let each = if wide { 8 } else { 4 };
    let room = r.len().saturating_sub(at) / each;
    (0..n.min(room).min(MOST_POINTS))
        .map(|i| {
            let o = at + i * each;
            if wide {
                point(r, o)
            } else {
                (f64::from(r.i16_at(o)), f64::from(r.i16_at(o + 2)))
            }
        })
        .collect()
}

/// `PolyPolygon`'s and `PolyPolyline`'s: the counts, then every point.
fn polys(r: &[u8], wide: bool) -> Vec<Vec<(f64, f64)>> {
    let n = (r.u32_at(24) as usize).min(MOST_POINTS);
    let total = r.u32_at(28) as usize;
    let counts: Vec<usize> = (0..n.min(r.len() / 4))
        .map(|i| r.u32_at(32 + i * 4) as usize)
        .collect();
    let all = points(r, 32 + n * 4, total, wide);
    let mut out = Vec::with_capacity(counts.len());
    let mut from = 0usize;
    for c in counts {
        let to = from.saturating_add(c).min(all.len());
        out.push(all[from..to].to_vec());
        from = to;
    }
    out
}

/// A region's rectangles: `RGNDATA`, a header and then the rectangles.
fn region(r: &[u8], at: usize, cb: usize) -> Vec<[f64; 4]> {
    let Some(data) = r.get(at..at.saturating_add(cb).min(r.len())) else {
        return Vec::new();
    };
    let n = (data.u32_at(8) as usize).min(MOST_POINTS);
    (0..n)
        .map_while(|i| {
            let o = 32 + i * 16;
            (o + 16 <= data.len()).then(|| rect(data, o))
        })
        .collect()
}

/// The bitmap info and bits a record points at, by offsets from its start.
fn bitmap(r: &[u8], at: usize) -> Option<(&[u8], &[u8])> {
    let (off_bmi, cb_bmi) = (r.u32_at(at) as usize, r.u32_at(at + 4) as usize);
    let (off_bits, cb_bits) = (r.u32_at(at + 8) as usize, r.u32_at(at + 12) as usize);
    if cb_bmi == 0 {
        return None;
    }
    let bmi = r.get(off_bmi..off_bmi.checked_add(cb_bmi)?)?;
    let bits = r.get(off_bits..off_bits.checked_add(cb_bits)?.min(r.len()))?;
    Some((bmi, bits))
}

fn logfont(r: &[u8], at: usize) -> Font {
    let face: Vec<u16> = (0..32)
        .map(|i| r.u16_at(at + 28 + i * 2))
        .take_while(|&c| c != 0)
        .collect();
    Font {
        height: f64::from(r.i32_at(at)),
        escapement: f64::from(r.i32_at(at + 8)),
        weight: r.u32_at(at + 16),
        italic: r.u8_at(at + 20) != 0,
        underline: r.u8_at(at + 21) != 0,
        strike: r.u8_at(at + 22) != 0,
        charset: r.u8_at(at + 23),
        family: r.u8_at(at + 27),
        face: String::from_utf16_lossy(&face),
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

fn brush(style: u32, color: Rgb, hatch: u32) -> Brush {
    match style {
        1 => Brush::Null,
        2 => Brush::Hatch(hatch, color),
        0 => Brush::Solid(color),
        _ => Brush::Solid([128, 128, 128]),
    }
}

fn record(p: &mut Player, kind: u32, r: &[u8]) {
    match kind {
        2..=6 | 85..=89 => {
            let wide = kind <= 6;
            let pts = points(r, 28, r.u32_at(24) as usize, wide);
            match if wide { kind } else { kind - 83 } {
                2 => p.bezier(&pts, false),
                3 => p.polygon(&pts),
                4 => p.polyline(&pts),
                5 => p.bezier(&pts, true),
                _ => p.polyline_to(&pts),
            }
        }
        7 | 90 => p.poly_polyline(&polys(r, kind == 7)),
        8 | 91 => p.poly_polygon(&polys(r, kind == 8)),
        56 | 92 => {
            let wide = kind == 56;
            let n = (r.u32_at(24) as usize).min(MOST_POINTS);
            let pts = points(r, 28, n, wide);
            let at = 28 + n * if wide { 8 } else { 4 };
            let kinds = r.get(at..(at + n).min(r.len())).unwrap_or(&[]);
            p.poly_draw(&pts, kinds);
        }
        9 => p.dc.win_ext = point(r, 8),
        10 => p.dc.win_org = point(r, 8),
        11 => p.dc.vp_ext = point(r, 8),
        12 => p.dc.vp_org = point(r, 8),
        31 | 32 => {
            let scale = |v: f64, num: i32, den: i32| {
                if den == 0 {
                    v
                } else {
                    v * f64::from(num) / f64::from(den)
                }
            };
            let ext = if kind == 31 {
                &mut p.dc.vp_ext
            } else {
                &mut p.dc.win_ext
            };
            *ext = (
                scale(ext.0, r.i32_at(8), r.i32_at(12)),
                scale(ext.1, r.i32_at(16), r.i32_at(20)),
            );
        }
        17 => {
            let mode = r.u32_at(8);
            // Into a mode of its own extents from a fixed one: the scale it
            // had is where they start.
            if matches!(mode, 7 | 8) && matches!(p.dc.map_mode, 2..=6) {
                let page = p.page();
                p.dc.win_ext = (1.0, 1.0);
                p.dc.vp_ext = (page.a, page.d);
                p.dc.win_org = (0.0, 0.0);
                p.dc.vp_org = (page.e, page.f);
            }
            p.dc.map_mode = mode;
        }
        35 => p.dc.world = xform(r, 8),
        36 => {
            let x = xform(r, 8);
            p.dc.world = match r.u32_at(32) {
                1 => Xform::ID,
                2 => x.then(&p.dc.world),
                3 => p.dc.world.then(&x),
                4 => x,
                _ => p.dc.world,
            };
        }
        33 => p.save(),
        34 => p.restore(r.i32_at(8)),
        18 => p.dc.bk_opaque = r.u32_at(8) == 2,
        19 => p.dc.evenodd = r.u32_at(8) == 1,
        22 => p.dc.text_align = r.u32_at(8),
        24 => p.dc.text_color = colour(p, r, 8),
        25 => p.dc.bk_color = colour(p, r, 8),
        57 => p.dc.arc_clockwise = r.u32_at(8) == 2,
        58 => {
            // An integer by the specification; some writers put a float.
            let v = r.u32_at(8);
            p.dc.miter = if v > 0x1000_0000 {
                f64::from(f32::from_bits(v))
            } else {
                f64::from(v)
            };
        }
        37 => {
            let h = r.u32_at(8);
            let object = if h & 0x8000_0000 != 0 {
                Player::stock(h & 0x7fff_ffff)
            } else {
                p.object(h as usize)
            };
            if let Some(o) = object {
                p.select(o);
            }
        }
        40 => p.delete_object(r.u32_at(8) as usize),
        38 => {
            let pen = Pen {
                style: r.u32_at(12),
                width: f64::from(r.i32_at(16)),
                color: colour(p, r, 24),
                dashes: Vec::new(),
            };
            p.put_object(r.u32_at(8) as usize, Object::Pen(pen));
        }
        95 => {
            let n = (r.u32_at(48) as usize).min(64);
            let pen = if r.u32_at(36) == 1 {
                Pen::null()
            } else {
                Pen {
                    style: r.u32_at(28),
                    width: f64::from(r.u32_at(32)),
                    color: colour(p, r, 40),
                    dashes: (0..n).map(|i| f64::from(r.u32_at(52 + i * 4))).collect(),
                }
            };
            p.put_object(r.u32_at(8) as usize, Object::Pen(pen));
        }
        39 => {
            let b = brush(r.u32_at(12), colour(p, r, 16), r.u32_at(20));
            p.put_object(r.u32_at(8) as usize, Object::Brush(b));
        }
        93 | 94 => {
            let picture = bitmap(r, 16).and_then(|(bmi, bits)| {
                dib::picture(
                    bmi,
                    bits,
                    r.u32_at(12),
                    &Options {
                        palette: &p.palette,
                        ..Options::default()
                    },
                )
            });
            let b = match picture {
                Some(pic) => Brush::Pattern(Rc::new(pic)),
                None => Brush::Solid([128, 128, 128]),
            };
            p.put_object(r.u32_at(8) as usize, Object::Brush(b));
        }
        82 => p.put_object(r.u32_at(8) as usize, Object::Font(logfont(r, 12))),
        49 => {
            let n = usize::from(r.u16_at(14));
            p.put_object(
                r.u32_at(8) as usize,
                Object::Palette(palette_entries(r, 16, n)),
            );
        }
        48 => {
            let slot = r.u32_at(8);
            if slot & 0x8000_0000 != 0 {
                p.palette.clear();
            } else {
                p.select_palette(slot as usize);
            }
        }
        50 => {
            let n = r.u32_at(16) as usize;
            let colors = palette_entries(r, 20, n);
            p.set_palette_entries(Some(r.u32_at(8) as usize), r.u32_at(12) as usize, &colors);
        }
        99 | 122 => p.put_object(r.u32_at(8) as usize, Object::Other),
        27 => {
            let (x, y) = point(r, 8);
            p.move_to(x, y);
        }
        54 => {
            let (x, y) = point(r, 8);
            p.line_to(x, y);
        }
        43 => {
            let b = rect(r, 8);
            p.rectangle(b[0], b[1], b[2], b[3]);
        }
        44 => {
            let b = rect(r, 8);
            let (w, h) = point(r, 24);
            p.round_rect(b[0], b[1], b[2], b[3], w, h);
        }
        42 => {
            let b = rect(r, 8);
            p.ellipse(b[0], b[1], b[2], b[3]);
        }
        45 | 46 | 47 | 55 => {
            p.dc.advanced = p.dc.world != Xform::ID;
            let kind = match kind {
                45 => Arc::Open,
                46 => Arc::Chord,
                47 => Arc::Pie,
                _ => Arc::OpenTo,
            };
            p.arc(kind, rect(r, 8), point(r, 24), point(r, 32));
        }
        41 => p.angle_arc(
            point(r, 8),
            f64::from(r.u32_at(16)),
            f64::from(r.f32_at(20)),
            f64::from(r.f32_at(24)),
        ),
        15 => {
            let (x, y) = point(r, 8);
            p.set_pixel(x, y, colour(p, r, 16));
        }
        59 => p.begin_path(),
        60 => p.end_path(),
        61 => p.close_figure(),
        62 => p.fill_path(true, false),
        63 => p.fill_path(true, true),
        64 => p.fill_path(false, true),
        67 => p.clip_path(r.u32_at(8)),
        68 => p.abort_path(),
        29 => {
            let b = rect(r, 8);
            p.exclude_clip(b[0], b[1], b[2], b[3]);
        }
        30 => {
            let b = rect(r, 8);
            p.intersect_clip(b[0], b[1], b[2], b[3]);
        }
        75 => {
            let cb = r.u32_at(8) as usize;
            let mode = r.u32_at(12);
            if cb == 0 {
                p.clip_region(None, mode);
            } else {
                let rects = region(r, 16, cb);
                p.clip_region(Some(&rects), mode);
            }
        }
        71 | 72 => {
            let cb = r.u32_at(24) as usize;
            let b = match p.object(r.u32_at(28) as usize) {
                Some(Object::Brush(b)) => b,
                _ => match Player::stock(r.u32_at(28) & 0x7fff_ffff) {
                    Some(Object::Brush(b)) => b,
                    _ => Brush::Solid(BLACK),
                },
            };
            let rects = region(r, if kind == 71 { 32 } else { 40 }, cb);
            p.fill_region(&rects, false, &b, kind == 72);
        }
        74 => {
            let rects = region(r, 28, r.u32_at(24) as usize);
            let b = p.dc.brush.clone();
            p.fill_region(&rects, false, &b, false);
        }
        76 | 77 | 114 | 116 => blit(p, kind, r),
        78 => mask_blit(p, r),
        80 => {
            let (x, y) = point(r, 24);
            let part = [
                i64::from(r.i32_at(32)),
                i64::from(r.i32_at(36)),
                i64::from(r.i32_at(40)),
                i64::from(r.i32_at(44)),
            ];
            let picture = bitmap(r, 48).and_then(|(bmi, bits)| {
                dib::picture(
                    bmi,
                    bits,
                    r.u32_at(64),
                    &Options {
                        part: Some(part),
                        palette: &p.palette,
                        ..Options::default()
                    },
                )
            });
            if let Some(pic) = picture {
                p.image(x, y, part[2] as f64, part[3] as f64, &pic, 0x00CC_0020, 1.0);
            }
        }
        81 => {
            let (x, y) = point(r, 24);
            let (w, h) = point(r, 72);
            let rop = r.u32_at(68);
            let part = [
                i64::from(r.i32_at(32)),
                i64::from(r.i32_at(36)),
                i64::from(r.i32_at(40)),
                i64::from(r.i32_at(44)),
            ];
            match bitmap(r, 48) {
                Some((bmi, bits)) => {
                    let opts = Options {
                        part: Some(part),
                        key: dib::rop_key(rop),
                        palette: &p.palette,
                        ..Options::default()
                    };
                    if let Some(pic) = dib::picture(bmi, bits, r.u32_at(64), &opts) {
                        p.image(x, y, w, h, &pic, rop, 1.0);
                    }
                }
                None => p.pat_blt(x, y, w, h, rop),
            }
        }
        118 => gradient(p, r),
        83 | 84 => {
            p.dc.advanced = r.u32_at(24) == 2;
            text(p, r, 36, kind == 84);
        }
        96 | 97 => {
            p.dc.advanced = r.u32_at(24) == 2;
            let n = (r.u32_at(36) as usize).min(4096);
            for i in 0..n {
                text(p, r, 40 + i * 40, kind == 97);
            }
        }
        108 => small_text(p, r),
        _ => {}
    }
}

fn xform(r: &[u8], at: usize) -> Xform {
    let f = |k: usize| f64::from(r.f32_at(at + k * 4));
    let x = Xform {
        a: f(0),
        b: f(1),
        c: f(2),
        d: f(3),
        e: f(4),
        f: f(5),
    };
    if x.is_finite() { x } else { Xform::ID }
}

/// `BitBlt`, `StretchBlt`, `AlphaBlend`, `TransparentBlt`: a destination,
/// a raster operation or a blend, a source part and its bitmap.
fn blit(p: &mut Player, kind: u32, r: &[u8]) {
    let (x, y) = point(r, 24);
    let (w, h) = point(r, 32);
    let op = r.u32_at(40);
    let (sx, sy) = (i64::from(r.i32_at(44)), i64::from(r.i32_at(48)));
    let Some((bmi, bits)) = bitmap(r, 84) else {
        if kind == 76 {
            p.pat_blt(x, y, w, h, op);
        }
        return;
    };
    let size = if kind == 76 {
        None
    } else {
        Some((i64::from(r.i32_at(100)), i64::from(r.i32_at(104))))
    };
    let part = match size {
        Some((sw, sh)) => Some([sx, sy, sw, sh]),
        None if (sx, sy) != (0, 0) => Some([sx, sy, w.abs() as i64, h.abs() as i64]),
        None => None,
    };
    let mut opts = Options {
        part,
        palette: &p.palette,
        ..Options::default()
    };
    let (rop, opacity) = match kind {
        114 => {
            opts.alpha = (op >> 24) & 1 != 0;
            (0x00CC_0020, f64::from((op >> 16) & 0xff) / 255.0)
        }
        116 => {
            opts.key = Some(colour(p, r, 40));
            (0x00CC_0020, 1.0)
        }
        _ => {
            opts.key = dib::rop_key(op);
            (op, 1.0)
        }
    };
    if let Some(pic) = dib::picture(bmi, bits, r.u32_at(80), &opts) {
        p.image(x, y, w, h, &pic, rop, opacity);
    }
}

/// `MaskBlt`: the source where its mask is set, nothing where it is not.
fn mask_blit(p: &mut Player, r: &[u8]) {
    let (x, y) = point(r, 24);
    let (w, h) = point(r, 32);
    let Some((bmi, bits)) = bitmap(r, 84) else {
        return;
    };
    let mask = bitmap(r, 112);
    let picture = match mask {
        Some((mbmi, mbits)) => dib::masked(bmi, bits, r.u32_at(80), mbmi, mbits),
        None => dib::picture(
            bmi,
            bits,
            r.u32_at(80),
            &Options {
                palette: &p.palette,
                ..Options::default()
            },
        ),
    };
    if let Some(pic) = picture {
        p.image(x, y, w, h, &pic, 0x00CC_0020, 1.0);
    }
}

/// `GradientFill`: corners with colours, joined as rectangles shaded along
/// x or y, or as triangles.
fn gradient(p: &mut Player, r: &[u8]) {
    let nv = (r.u32_at(24) as usize).min(MOST_POINTS);
    let n = (r.u32_at(28) as usize).min(MOST_POINTS);
    let mode = r.u32_at(32);
    if 36 + nv * 16 > r.len() {
        return;
    }
    let vertex = |i: usize| -> Option<((f64, f64), Rgb)> {
        (i < nv).then(|| {
            let o = 36 + i * 16;
            (
                point(r, o),
                [
                    (r.u16_at(o + 8) >> 8) as u8,
                    (r.u16_at(o + 10) >> 8) as u8,
                    (r.u16_at(o + 12) >> 8) as u8,
                ],
            )
        })
    };
    let at = 36 + nv * 16;
    for i in 0..n {
        if mode == 2 {
            let o = at + i * 12;
            let (Some(a), Some(b), Some(c)) = (
                vertex(r.u32_at(o) as usize),
                vertex(r.u32_at(o + 4) as usize),
                vertex(r.u32_at(o + 8) as usize),
            ) else {
                continue;
            };
            p.gradient_triangle([a.0, b.0, c.0], [a.1, b.1, c.1]);
        } else {
            let o = at + i * 8;
            let (Some(a), Some(b)) = (
                vertex(r.u32_at(o) as usize),
                vertex(r.u32_at(o + 4) as usize),
            ) else {
                continue;
            };
            p.gradient_rect(a.0, b.0, a.1, b.1, mode == 1);
        }
    }
}

/// `EMRTEXT` at `at`: where, how many characters, the string, options, a
/// rectangle, and the spacing.
fn text(p: &mut Player, r: &[u8], at: usize, wide: bool) {
    let (x, y) = point(r, at);
    let n = (r.u32_at(at + 8) as usize).min(1 << 16);
    let off = r.u32_at(at + 12) as usize;
    let options = r.u32_at(at + 16);
    let rect = rect(r, at + 20);
    let off_dx = r.u32_at(at + 36) as usize;
    let string = if wide {
        let units: Vec<u16> = (0..n)
            .map_while(|i| {
                r.get(off + i * 2..off + i * 2 + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let bytes = r.get(off..(off + n).min(r.len())).unwrap_or(&[]);
        crate::gdi::decode(bytes, p.dc.font.charset)
    };
    let per = if options & 0x2000 != 0 { 2 } else { 1 };
    let dx: Vec<f64> = if off_dx > 0 {
        (0..n * per)
            .map_while(|i| {
                r.get(off_dx + i * 4..off_dx + i * 4 + 4)
                    .map(|_| f64::from(r.i32_at(off_dx + i * 4)))
            })
            .collect()
    } else {
        Vec::new()
    };
    let dx = (dx.len() >= n * per && n > 0).then_some(dx.as_slice());
    let has_rect = rect[2] != rect[0] && rect[3] != rect[1];
    p.text(x, y, &string, dx, options, has_rect.then_some(rect));
}

/// `SmallTextOut`: a short string with no spacing, a rectangle unless its
/// options say there is none, eight-bit characters where they say so.
fn small_text(p: &mut Player, r: &[u8]) {
    let (x, y) = point(r, 8);
    let n = (r.u32_at(16) as usize).min(1 << 16);
    let options = r.u32_at(20);
    p.dc.advanced = r.u32_at(24) == 2;
    let (rect, at) = if options & 0x100 != 0 {
        (None, 36)
    } else {
        (Some(rect(r, 36)), 52)
    };
    let string = if options & 0x200 != 0 {
        let bytes = r.get(at..(at + n).min(r.len())).unwrap_or(&[]);
        crate::gdi::decode(bytes, p.dc.font.charset)
    } else {
        let units: Vec<u16> = (0..n).map(|i| r.u16_at(at + i * 2)).collect();
        String::from_utf16_lossy(&units)
    };
    p.text(x, y, &string, None, options & !0x300, rect);
}
