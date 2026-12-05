//! What is done to a picture's pixels after the system hands them over: the
//! turn a photo's EXIF asks for, the stretch of a stored photo a zoomed view
//! needs, and a film's frame from the decoder's planes. Plain Rust, so a
//! desktop's tests see it work.

use crate::{Picture, Taken};

/// A photo as it is stored: its pixels before the turn its EXIF asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    pub width: u32,
    pub height: u32,
    /// EXIF's orientation, 1 to 8; 1 when the file names none.
    pub orientation: u8,
}

/// Where an upright point is in the stored pixels, both as shares of their
/// side, for EXIF's orientation `o`. 5 to 8 turn the picture a quarter.
fn stored_point(o: u8, u: f32, v: f32) -> (f32, f32) {
    match o {
        2 => (1.0 - u, v),
        3 => (1.0 - u, 1.0 - v),
        4 => (u, 1.0 - v),
        5 => (v, u),
        6 => (v, 1.0 - u),
        7 => (1.0 - v, 1.0 - u),
        8 => (1.0 - v, u),
        _ => (u, v),
    }
}

impl Stored {
    /// Its size as it is seen, upright.
    pub fn upright(&self) -> (u32, u32) {
        if (5..=8).contains(&self.orientation) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// A stretch of the upright picture, as shares of it — left, top,
    /// right, bottom — in the stored pixels: left, top, width, height.
    pub fn stored_rect(&self, upright: [f32; 4]) -> [u32; 4] {
        let [l, t, r, b] = upright.map(|x| x.clamp(0.0, 1.0));
        let (a, c) = (
            stored_point(self.orientation, l, t),
            stored_point(self.orientation, r, b),
        );
        let (x0, x1) = (a.0.min(c.0), a.0.max(c.0));
        let (y0, y1) = (a.1.min(c.1), a.1.max(c.1));
        let (w, h) = (self.width as f32, self.height as f32);
        let left = (x0 * w).floor() as u32;
        let top = (y0 * h).floor() as u32;
        let right = ((x1 * w).ceil() as u32).clamp(left + 1, self.width.max(left + 1));
        let bottom = ((y1 * h).ceil() as u32).clamp(top + 1, self.height.max(top + 1));
        [left, top, right - left, bottom - top]
    }
}

/// The power of two a decoder skips by, for `have` pixels to come out at no
/// fewer than `want`: drawing a photo smaller than it is decoded wastes only
/// memory, drawing it larger shows its pixels.
pub fn sample_for(have: u32, want: u32) -> u32 {
    let mut s = 1;
    while have / (s * 2) >= want.max(1) {
        s *= 2;
    }
    s
}

impl Picture {
    /// The picture turned as EXIF's orientation `o` asks: upright.
    pub fn oriented(self, o: u8) -> Picture {
        if !(2..=8).contains(&o) || self.width == 0 || self.height == 0 {
            return self;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (ow, oh) = if o >= 5 { (h, w) } else { (w, h) };
        let mut rgba = vec![0u8; ow * oh * 4];
        for y in 0..oh {
            for x in 0..ow {
                // The same turn as `stored_point`, on pixel centres.
                let (sx, sy) = match o {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let from = (sy * w + sx) * 4;
                let to = (y * ow + x) * 4;
                rgba[to..to + 4].copy_from_slice(&self.rgba[from..from + 4]);
            }
        }
        Picture {
            width: ow as u32,
            height: oh as u32,
            rgba,
        }
    }
}

impl Picture {
    /// A stretch of it — left, top, width, height — kept inside it.
    pub fn cut(&self, rect: [u32; 4]) -> Picture {
        let [l, t, w, h] = rect;
        let l = l.min(self.width.saturating_sub(1));
        let t = t.min(self.height.saturating_sub(1));
        let w = w.min(self.width - l).max(1);
        let h = h.min(self.height - t).max(1);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in t..t + h {
            let from = ((y * self.width + l) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[from..from + (w * 4) as usize]);
        }
        Picture {
            width: w,
            height: h,
            rgba,
        }
    }
}

/// A place as ISO 6709 writes it in a film, `+41.0123+028.9784/`: degrees
/// north and east.
pub fn iso6709(s: &str) -> Option<(f64, f64)> {
    let s = s.trim().trim_end_matches('/');
    let signs: Vec<usize> = s
        .char_indices()
        .filter(|&(_, c)| c == '+' || c == '-')
        .map(|(i, _)| i)
        .collect();
    if signs.len() < 2 || signs[0] != 0 {
        return None;
    }
    let end = signs.get(2).copied().unwrap_or(s.len());
    let lat: f64 = s[..signs[1]].parse().ok()?;
    let lon: f64 = s[signs[1]..end].parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

/// A number EXIF writes as a fraction or a decimal: `4730/1000`, `1.8`.
fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    let n = match s.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => s.parse().ok()?,
    };
    (n.is_finite() && n > 0.0).then_some(n)
}

/// A number with one decimal, none when it is whole: `1.8`, `2`.
fn short(n: f64) -> String {
    let s = format!("{n:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// EXIF's values as a camera's screen says them: `f/1.8`, `1/120 s`,
/// `ISO 100`, `4.7 mm`.
#[allow(clippy::too_many_arguments)]
pub fn taken_said(
    when: String,
    make: String,
    model: String,
    place: Option<(f64, f64)>,
    f: &str,
    t: &str,
    iso: &str,
    focal: &str,
) -> Taken {
    Taken {
        when,
        make,
        model,
        place,
        aperture: number(f)
            .map(|f| format!("f/{}", short(f)))
            .unwrap_or_default(),
        exposure: number(t)
            .map(|t| {
                if t < 1.0 {
                    format!("1/{} s", (1.0 / t).round())
                } else {
                    format!("{} s", short(t))
                }
            })
            .unwrap_or_default(),
        iso: iso
            .split(',')
            .next()
            .and_then(number)
            .map(|n| format!("ISO {}", n.round()))
            .unwrap_or_default(),
        focal: number(focal)
            .map(|f| format!("{} mm", short(f)))
            .unwrap_or_default(),
    }
}

/// EXIF's orientation for a film's turn, clockwise degrees.
pub fn orientation_of_turn(degrees: u32) -> u8 {
    match degrees % 360 {
        90 => 6,
        180 => 3,
        270 => 8,
        _ => 1,
    }
}

/// A decoder's frame in YUV 4:2:0, three planes with their strides, and the
/// part of it that is picture.
#[derive(Debug)]
pub struct Planes<'a> {
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub y_row: usize,
    pub uv_row: usize,
    /// 1 when U and V are planes of their own, 2 when they are interleaved.
    pub uv_step: usize,
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

/// A frame as straight RGBA, every `n`th pixel so its longer side is at
/// most `edge`, then turned `degrees` clockwise. BT.709 for HD, BT.601
/// below it, both in the video range, as players read them.
pub fn rgba_of_yuv(p: &Planes, edge: u32, degrees: u32) -> Picture {
    let long = p.width.max(p.height).max(1);
    let n = long.div_ceil(edge.max(1)).max(1) as usize;
    let (ow, oh) = (p.width as usize / n, p.height as usize / n);
    let hd = p.height >= 720;
    let (rv, gu, gv, bu) = if hd {
        (1.793, 0.213, 0.533, 2.112)
    } else {
        (1.596, 0.392, 0.813, 2.017)
    };
    let mut rgba = vec![255u8; ow * oh * 4];
    let get = |plane: &[u8], i: usize| plane.get(i).copied().unwrap_or(128);
    for oy in 0..oh {
        let sy = p.top as usize + oy * n;
        for ox in 0..ow {
            let sx = p.left as usize + ox * n;
            let y = get(p.y, sy * p.y_row + sx) as f32;
            let c = (sy / 2) * p.uv_row + (sx / 2) * p.uv_step;
            let u = get(p.u, c) as f32 - 128.0;
            let v = get(p.v, c) as f32 - 128.0;
            let l = (y - 16.0) * (255.0 / 219.0) + 0.5;
            let to = (oy * ow + ox) * 4;
            rgba[to] = (l + rv * v).clamp(0.0, 255.0) as u8;
            rgba[to + 1] = (l - gu * u - gv * v).clamp(0.0, 255.0) as u8;
            rgba[to + 2] = (l + bu * u).clamp(0.0, 255.0) as u8;
        }
    }
    Picture {
        width: ow as u32,
        height: oh as u32,
        rgba,
    }
    .oriented(orientation_of_turn(degrees))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose every pixel says where it is: red its column, green
    /// its row.
    fn numbered(w: u32, h: u32) -> Picture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        Picture {
            width: w,
            height: h,
            rgba,
        }
    }

    fn at(p: &Picture, x: u32, y: u32) -> (u8, u8) {
        let i = ((y * p.width + x) * 4) as usize;
        (p.rgba[i], p.rgba[i + 1])
    }

    #[test]
    fn a_photo_is_turned_as_its_exif_asks() {
        let p = numbered(3, 2);
        // 6: a phone held upright; the stored bottom-left is seen top-left.
        let six = p.clone().oriented(6);
        assert_eq!((six.width, six.height), (2, 3));
        assert_eq!(at(&six, 0, 0), (0, 1));
        assert_eq!(at(&six, 1, 0), (0, 0));
        assert_eq!(at(&six, 0, 2), (2, 1));
        // 8 the other way; 3 upside down; 1 untouched.
        let eight = p.clone().oriented(8);
        assert_eq!(at(&eight, 0, 0), (2, 0));
        let three = p.clone().oriented(3);
        assert_eq!(at(&three, 0, 0), (2, 1));
        assert_eq!(p.clone().oriented(1), p);
    }

    #[test]
    fn every_orientation_and_its_stretch_agree() {
        // The stretch a zoomed view asks for, read from the stored pixels and
        // turned, is the same stretch of the upright picture.
        let p = numbered(8, 6);
        for o in 1..=8u8 {
            let stored = Stored {
                width: 8,
                height: 6,
                orientation: o,
            };
            let upright = p.clone().oriented(o);
            assert_eq!((upright.width, upright.height), stored.upright());
            let (uw, uh) = stored.upright();
            // The upright picture's top-left quarter.
            let [l, t, w, h] = stored.stored_rect([0.0, 0.0, 0.5, 0.5]);
            let mut part = Vec::new();
            for y in t..t + h {
                for x in l..l + w {
                    part.extend_from_slice(&[x as u8, y as u8, 0, 255]);
                }
            }
            let part = Picture {
                width: w,
                height: h,
                rgba: part,
            }
            .oriented(o);
            assert_eq!(
                (part.width, part.height),
                (uw / 2, uh / 2),
                "orientation {o}"
            );
            for y in 0..part.height {
                for x in 0..part.width {
                    assert_eq!(at(&part, x, y), at(&upright, x, y), "orientation {o}");
                }
            }
        }
    }

    #[test]
    fn a_stretch_is_cut_and_kept_inside() {
        let p = numbered(4, 3);
        let c = p.cut([1, 1, 2, 2]);
        assert_eq!((c.width, c.height), (2, 2));
        assert_eq!(at(&c, 0, 0), (1, 1));
        assert_eq!(at(&c, 1, 1), (2, 2));
        let edge = p.cut([3, 2, 9, 9]);
        assert_eq!((edge.width, edge.height), (1, 1));
        assert_eq!(at(&edge, 0, 0), (3, 2));
    }

    #[test]
    fn a_films_place_and_a_cameras_numbers_are_read() {
        assert_eq!(iso6709("+41.0123+028.9784/"), Some((41.0123, 28.9784)));
        assert_eq!(
            iso6709("-33.8688+151.2093+012.0/"),
            Some((-33.8688, 151.2093))
        );
        assert_eq!(iso6709(""), None);
        let t = taken_said(
            String::new(),
            String::new(),
            String::new(),
            None,
            "1.8",
            "0.008333",
            "100",
            "4730/1000",
        );
        assert_eq!(
            (
                t.aperture.as_str(),
                t.exposure.as_str(),
                t.iso.as_str(),
                t.focal.as_str()
            ),
            ("f/1.8", "1/120 s", "ISO 100", "4.7 mm")
        );
        let t = taken_said(
            String::new(),
            String::new(),
            String::new(),
            None,
            "2",
            "1/50",
            "",
            "",
        );
        assert_eq!(
            (t.aperture.as_str(), t.exposure.as_str()),
            ("f/2", "1/50 s")
        );
        assert_eq!(t.iso, "");
    }

    #[test]
    fn a_decoder_skips_by_powers_of_two_and_never_below_the_screen() {
        assert_eq!(sample_for(4000, 1220), 2);
        assert_eq!(sample_for(8160, 1220), 4);
        assert_eq!(sample_for(1000, 1220), 1);
        assert_eq!(sample_for(2440, 1220), 2);
    }

    #[test]
    fn a_frame_is_read_from_its_planes_and_turned() {
        // A 4×2 frame, grey but for one white pixel at its top right.
        let mut y = vec![126u8; 4 * 2];
        y[3] = 235;
        let uv = vec![128u8; 2];
        let p = Planes {
            y: &y,
            u: &uv,
            v: &uv,
            y_row: 4,
            uv_row: 2,
            uv_step: 1,
            left: 0,
            top: 0,
            width: 4,
            height: 2,
        };
        let flat = rgba_of_yuv(&p, 4, 0);
        assert_eq!((flat.width, flat.height), (4, 2));
        assert_eq!(&flat.rgba[12..16], &[255, 255, 255, 255]);
        assert_eq!(flat.rgba[0], 128);
        // Turned a quarter, the white pixel is at the bottom right.
        let turned = rgba_of_yuv(&p, 4, 90);
        assert_eq!((turned.width, turned.height), (2, 4));
        let i = ((3 * 2 + 1) * 4) as usize;
        assert_eq!(&turned.rgba[i..i + 4], &[255, 255, 255, 255]);
        // At most two pixels on its longer side: every second one.
        let half = rgba_of_yuv(&p, 2, 0);
        assert_eq!((half.width, half.height), (2, 1));
    }
}
