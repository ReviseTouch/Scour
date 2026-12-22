//! One layer: what it says of itself, and how it is laid on those below.

use super::{Of, Xcf, tiles};

pub(super) struct Layer {
    size: (usize, usize),
    /// Colour, grey or by the palette, each with transparency or without.
    kind: u32,
    at: (i64, i64),
    strength: f32,
    visible: bool,
    mode: u32,
    /// A folder of layers, and the way to this one through the folders.
    group: bool,
    way: Vec<u32>,
    pixels: usize,
    mask: usize,
}

impl Layer {
    pub fn read(file: Xcf, at: usize) -> Option<Layer> {
        let size = (file.u32(at)? as usize, file.u32(at + 4)? as usize);
        let kind = file.u32(at + 8)?;
        let name = file.u32(at + 12)? as usize;
        let (properties, end) = file.properties((at + 16).checked_add(name)?)?;
        let (pixels, end) = file.place(end)?;
        let (mask, _) = file.place(end)?;
        let mut out = Layer {
            size,
            kind,
            at: (0, 0),
            strength: 1.0,
            visible: true,
            mode: 0,
            group: false,
            way: Vec::new(),
            pixels,
            mask,
        };
        let mut masked = false;
        for (what, value) in properties {
            let words = value.as_chunks::<4>().0;
            let word = |n: usize| words.get(n).map(|b| u32::from_be_bytes(*b));
            match what {
                6 => out.strength = word(0)?.min(255) as f32 / 255.0,
                7 => out.mode = word(0)?,
                8 => out.visible = word(0)? != 0,
                11 => masked = word(0)? != 0,
                15 => out.at = (i64::from(word(0)? as i32), i64::from(word(1)? as i32)),
                29 => out.group = true,
                30 => out.way = words.iter().map(|b| u32::from_be_bytes(*b)).collect(),
                33 => out.strength = f32::from_bits(word(0)?).clamp(0.0, 1.0),
                _ => {}
            }
        }
        if !masked {
            out.mask = 0;
        }
        Some(out)
    }

    /// Laid on `under`, whose colours are already as strong as they are
    /// opaque.
    pub fn lay(&self, of: &Of, strength: f32, under: &mut [[f32; 4]]) -> Option<()> {
        let parts = [3, 4, 1, 2, 1, 2].get(self.kind as usize).copied()?;
        let seen = self.seen(of)?;
        // The sum of what falls on each pixel drawn, and how much did.
        let (w, h) = (seen.1.0 - seen.0.0, seen.1.1 - seen.0.1);
        let mut sum = vec![[0f32; 4]; w * h];
        let mut covers = vec![1f32; w * h];
        if self.mask != 0 {
            let mut mask = vec![0f32; w * h];
            let sub = of.shrink * of.shrink;
            self.each(of, self.mask + self.mask_head(of)?, 1, seen, |n, p| {
                mask[n] += p[0] / sub as f32;
            });
            covers = mask;
        }
        let part = 1.0 / (of.shrink * of.shrink) as f32;
        self.each(of, self.pixels, parts, seen, |n, p| {
            let (c, a) = match self.kind {
                0 => ([p[0], p[1], p[2]], 1.0),
                1 => ([p[0], p[1], p[2]], p[3]),
                2 => ([p[0]; 3], 1.0),
                3 => ([p[0]; 3], p[1]),
                kind => {
                    let i = (p[0] * 255.0).round() as usize;
                    let c = of.colours.get(i).copied().unwrap_or_default();
                    (
                        c.map(|v| f32::from(v) / 255.0),
                        if kind == 5 { p[1] } else { 1.0 },
                    )
                }
            };
            let c = if of.precision.linear && self.kind < 4 {
                c.map(from_light)
            } else {
                c
            };
            let to = &mut sum[n];
            for k in 0..3 {
                to[k] += c[k] * a * part;
            }
            to[3] += a * part;
        });
        for y in 0..h {
            let row = (y + seen.0.1) * of.size.0 + seen.0.0;
            for x in 0..w {
                let n = y * w + x;
                let k = strength * covers[n];
                laid(sum[n].map(|v| v * k), self.mode, &mut under[row + x]);
            }
        }
        Some(())
    }

    /// A mask is a channel, which has a head of its own before its pixels.
    fn mask_head(&self, of: &Of) -> Option<usize> {
        let name = of.file.u32(self.mask + 8)? as usize;
        let (_, end) = of.file.properties((self.mask + 12).checked_add(name)?)?;
        of.file.place(end)?.0.checked_sub(self.mask)
    }

    /// The part of what is drawn that this layer may cover.
    fn seen(&self, of: &Of) -> Option<((usize, usize), (usize, usize))> {
        let span = |at: i64, len: usize, most: usize| {
            let step = of.shrink as i64;
            let from = at.div_euclid(step).clamp(0, most as i64) as usize;
            let to = (at + len as i64 + step - 1)
                .div_euclid(step)
                .clamp(0, most as i64) as usize;
            (from < to).then_some((from, to))
        };
        let (x0, x1) = span(self.at.0, self.size.0, of.size.0)?;
        let (y0, y1) = span(self.at.1, self.size.1, of.size.1)?;
        Some(((x0, y0), (x1, y1)))
    }

    /// Every pixel of the file, with the one drawn it falls on.
    fn each(
        &self,
        of: &Of,
        place: usize,
        parts: usize,
        ((x0, y0), (x1, y1)): ((usize, usize), (usize, usize)),
        mut put: impl FnMut(usize, &[f32]),
    ) {
        let step = of.shrink as i64;
        let drawn = |v: i64, from: usize, to: usize| {
            let v = v.div_euclid(step);
            (v >= from as i64 && v < to as i64).then(|| v as usize - from)
        };
        tiles::each(of, place, parts, |(tx, ty), tw, samples| {
            for (n, p) in samples.chunks_exact(parts).enumerate() {
                let x = self.at.0 + (tx + n % tw) as i64;
                let y = self.at.1 + (ty + n / tw) as i64;
                if let (Some(x), Some(y)) = (drawn(x, x0, x1), drawn(y, y0, y1)) {
                    put(y * (x1 - x0) + x, p);
                }
            }
        });
    }
}

/// The layers seen, each with its strength: not a folder, nor what is in one
/// that is hidden.
pub(super) fn shown(layers: &[Layer]) -> Vec<(usize, f32)> {
    // The folders by the way to them, a top one's its place among the top.
    let mut top = 0;
    let mut ways = Vec::with_capacity(layers.len());
    for l in layers {
        if l.way.is_empty() {
            ways.push(vec![top]);
            top += 1;
        } else {
            ways.push(l.way.clone());
        }
    }
    let folders: std::collections::HashMap<&[u32], &Layer> = ways
        .iter()
        .zip(layers)
        .filter(|(_, l)| l.group)
        .map(|(way, l)| (way.as_slice(), l))
        .collect();
    let mut out = Vec::new();
    for (n, l) in layers.iter().enumerate() {
        let mut strength = l.strength;
        let mut visible = l.visible && !l.group;
        for deep in 1..ways[n].len() {
            if let Some(folder) = folders.get(&ways[n][..deep]) {
                visible &= folder.visible;
                strength *= folder.strength;
            }
        }
        if visible && strength > 0.0 {
            out.push((n, strength));
        }
    }
    out
}

/// Light's own strength as a screen is told it.
fn from_light(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// `over` laid on `under`, both as strong as they are opaque: where both are,
/// by the layer's way of blending.
fn laid(over: [f32; 4], mode: u32, under: &mut [f32; 4]) {
    let (a, b) = (over[3], under[3]);
    if a <= 0.0 {
        return;
    }
    for k in 0..3 {
        let (s, d) = (over[k] / a, if b > 0.0 { under[k] / b } else { 0.0 });
        let both = match mode {
            3 | 30 => s * d,
            4 | 31 => s + d - s * d,
            5 | 23 if d < 0.5 => 2.0 * s * d,
            5 | 23 => 1.0 - 2.0 * (1.0 - s) * (1.0 - d),
            6 | 32 => (s - d).abs(),
            7 | 33 => (s + d).min(1.0),
            8 | 34 => (d - s).max(0.0),
            9 | 35 => s.min(d),
            10 | 36 => s.max(d),
            _ => s,
        };
        under[k] = over[k] * (1.0 - b) + under[k] * (1.0 - a) + both * a * b;
    }
    under[3] = a + b - a * b;
}
