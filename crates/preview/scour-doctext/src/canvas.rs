//! A picture drawn here, for what has no picture of its own: a song's notes,
//! a track on the ground. Rectangles, lines and dots on a plain ground,
//! their edges softened by how much of each pixel they cover, written out
//! as a PNG.

pub(crate) type Rgb = [u8; 3];

/// The ground a drawing sits on, and its faint lines.
pub(crate) const GROUND: Rgb = [0xfc, 0xfc, 0xfa];
pub(crate) const LINE: Rgb = [0xe8, 0xe7, 0xe1];

/// Twelve colours that stay apart from each other on the ground.
pub(crate) const COLOURS: [Rgb; 12] = [
    [0x1f, 0x77, 0xb4],
    [0xd6, 0x27, 0x28],
    [0x2c, 0xa0, 0x2c],
    [0xff, 0x7f, 0x0e],
    [0x94, 0x67, 0xbd],
    [0x8c, 0x56, 0x4b],
    [0xe3, 0x77, 0xc2],
    [0x17, 0xbe, 0xcf],
    [0xbc, 0xbd, 0x22],
    [0x39, 0x3b, 0x79],
    [0xad, 0x49, 0x4a],
    [0x63, 0x79, 0x39],
];

pub(crate) struct Canvas {
    pub w: u32,
    pub h: u32,
    rgb: Vec<u8>,
}

impl Canvas {
    pub fn new(w: u32, h: u32, ground: Rgb) -> Canvas {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for _ in 0..w * h {
            rgb.extend_from_slice(&ground);
        }
        Canvas { w, h, rgb }
    }

    /// `c` laid over one pixel, `a` of it.
    pub fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = ((y as u32 * self.w + x as u32) * 3) as usize;
        for k in 0..3 {
            let under = f32::from(self.rgb[i + k]);
            self.rgb[i + k] = (under + (f32::from(c[k]) - under) * a).round() as u8;
        }
    }

    /// A rectangle from `(x0, y0)` to `(x1, y1)`; a pixel it covers in part
    /// takes that part of it.
    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) {
        let (x0, x1) = (x0.min(x1).max(0.0), x0.max(x1).min(self.w as f32));
        let (y0, y1) = (y0.min(y1).max(0.0), y0.max(y1).min(self.h as f32));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for py in y0.floor() as i32..y1.ceil() as i32 {
            let cy = (y1.min(py as f32 + 1.0) - y0.max(py as f32)).clamp(0.0, 1.0);
            for px in x0.floor() as i32..x1.ceil() as i32 {
                let cx = (x1.min(px as f32 + 1.0) - x0.max(px as f32)).clamp(0.0, 1.0);
                self.blend(px, py, c, a * cx * cy);
            }
        }
    }

    /// A line `width` pixels wide with round ends.
    pub fn line(&mut self, p: (f32, f32), q: (f32, f32), width: f32, c: Rgb, a: f32) {
        let r = width / 2.0;
        let (x0, x1) = (p.0.min(q.0) - r - 1.0, p.0.max(q.0) + r + 1.0);
        let (y0, y1) = (p.1.min(q.1) - r - 1.0, p.1.max(q.1) + r + 1.0);
        if x1 < 0.0 || y1 < 0.0 || x0 > self.w as f32 || y0 > self.h as f32 {
            return;
        }
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len2 = dx * dx + dy * dy;
        for py in y0.max(0.0) as i32..=y1.min(self.h as f32 - 1.0) as i32 {
            for px in x0.max(0.0) as i32..=x1.min(self.w as f32 - 1.0) as i32 {
                let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                let t = if len2 > 0.0 {
                    (((cx - p.0) * dx + (cy - p.1) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (ex, ey) = (p.0 + t * dx - cx, p.1 + t * dy - cy);
                let d = (ex * ex + ey * ey).sqrt();
                let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.cover(px, py, c, a * cover);
                }
            }
        }
    }

    /// A pixel taken to `a` of `c` at least: a line's joints, drawn twice,
    /// do not darken.
    fn cover(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        let i = ((y as u32 * self.w + x as u32) * 3) as usize;
        let have = &self.rgb[i..i + 3];
        // How much of `c` the pixel already shows, by its farthest channel.
        let near = (0..3)
            .filter(|&k| c[k] != GROUND[k])
            .map(|k| {
                let span = f32::from(GROUND[k]) - f32::from(c[k]);
                ((f32::from(GROUND[k]) - f32::from(have[k])) / span).clamp(0.0, 1.0)
            })
            .fold(f32::NAN, f32::min);
        if near.is_nan() || a > near + 0.02 {
            self.blend(x, y, c, a);
        }
    }

    /// A filled circle.
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        for py in (y - r - 1.0).floor() as i32..=(y + r + 1.0).ceil() as i32 {
            for px in (x - r - 1.0).floor() as i32..=(x + r + 1.0).ceil() as i32 {
                let d = ((px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2)).sqrt();
                let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                self.blend(px, py, c, a * cover);
            }
        }
    }

    /// The inside of rings, even–odd: a hole is a ring inside another.
    pub fn fill(&mut self, rings: &[Vec<(f32, f32)>], c: Rgb, a: f32) {
        let mut xs = Vec::new();
        for py in 0..self.h as i32 {
            let y = py as f32 + 0.5;
            xs.clear();
            for ring in rings {
                for (i, &p) in ring.iter().enumerate() {
                    let q = ring[(i + 1) % ring.len()];
                    if (p.1 <= y) != (q.1 <= y) {
                        xs.push(p.0 + (y - p.1) / (q.1 - p.1) * (q.0 - p.0));
                    }
                }
            }
            xs.sort_by(f32::total_cmp);
            for pair in xs.as_chunks::<2>().0 {
                let (from, to) = (pair[0].max(0.0), pair[1].min(self.w as f32));
                for px in from.round() as i32..to.round() as i32 {
                    self.blend(px, py, c, a);
                }
            }
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.w, self.h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&self.rgb)
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_land_where_they_are_drawn() {
        let mut c = Canvas::new(20, 10, GROUND);
        c.rect(2.0, 2.0, 4.0, 4.0, [0, 0, 0], 1.0);
        c.line((10.0, 5.0), (18.0, 5.0), 2.0, [0, 0, 0], 1.0);
        c.dot(5.0, 8.0, 1.0, [0, 0, 0], 1.0);
        let at = |x: u32, y: u32| c.rgb[((y * 20 + x) * 3) as usize];
        assert_eq!(at(3, 3), 0);
        assert_eq!(at(0, 0), GROUND[0]);
        assert_eq!(at(14, 4), 0);
        assert_eq!(at(14, 1), GROUND[0]);
        let png = c.png().unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
