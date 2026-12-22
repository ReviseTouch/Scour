//! GIMP's own picture (`.xcf`): its layers laid over each other as GIMP
//! shows them, by their places, strengths, masks and the common ways of
//! blending. Each layer is made as small as what is asked for before it is
//! laid, so a large picture of many layers takes no more than one.

mod layer;
mod tiles;

use image::{DynamicImage, RgbaImage};

use layer::Layer;

const MOST_LAYERS: usize = 4096;
const MOST_SIDE: u32 = 1 << 18;

pub(super) fn is_xcf(head: &[u8]) -> bool {
    head.starts_with(b"gimp xcf ")
}

/// The file's numbers, all with their high byte first.
#[derive(Clone, Copy)]
struct Xcf<'a> {
    b: &'a [u8],
    /// Since version 11 a place in the file takes eight bytes.
    far: bool,
}

impl<'a> Xcf<'a> {
    fn u32(self, at: usize) -> Option<u32> {
        Some(u32::from_be_bytes(
            self.b.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    }

    /// A place in the file, and where what follows it is.
    fn place(self, at: usize) -> Option<(usize, usize)> {
        if self.far {
            let b = self.b.get(at..at.checked_add(8)?)?;
            Some((u64::from_be_bytes(b.try_into().ok()?) as usize, at + 8))
        } else {
            Some((self.u32(at)? as usize, at + 4))
        }
    }

    /// The properties from `at`, each its number and what it says, and where
    /// they end.
    fn properties(self, mut at: usize) -> Option<(Vec<(u32, &'a [u8])>, usize)> {
        let mut out = Vec::new();
        loop {
            let (kind, len) = (self.u32(at)?, self.u32(at + 4)? as usize);
            at += 8;
            if kind == 0 {
                return Some((out, at));
            }
            let end = at.checked_add(len)?;
            out.push((kind, self.b.get(at..end)?));
            at = end;
        }
    }
}

/// How a sample is written, and whether it is of light and not of ink.
#[derive(Clone, Copy)]
struct Precision {
    bytes: usize,
    float: bool,
    linear: bool,
}

/// What every layer is read by.
struct Of<'a> {
    file: Xcf<'a>,
    precision: Precision,
    packed: u8,
    colours: Vec<[u8; 3]>,
    /// The size drawn, and how many of the file's pixels one is, a side.
    size: (usize, usize),
    shrink: usize,
}

pub(super) fn draw(b: &[u8], side: u32) -> Option<DynamicImage> {
    let version: u32 = match b.get(9..13)? {
        b"file" => 0,
        [b'v', n @ ..] => std::str::from_utf8(n).ok()?.parse().ok()?,
        _ => return None,
    };
    let file = Xcf {
        b,
        far: version >= 11,
    };
    let (w, h) = (file.u32(14)?, file.u32(18)?);
    if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE {
        return None;
    }
    let (precision, at) = match version {
        0..=3 => (150, 26),
        _ => (file.u32(26)?, 30),
    };
    let (properties, mut at) = file.properties(at)?;
    let shrink = w.max(h).div_ceil(side.max(1)) as usize;
    let mut of = Of {
        file,
        precision: precision_of(precision, version),
        packed: 0,
        colours: Vec::new(),
        size: ((w as usize).div_ceil(shrink), (h as usize).div_ceil(shrink)),
        shrink,
    };
    for (kind, value) in properties {
        match (kind, value) {
            (1, [_, _, _, _, colours @ ..]) => of.colours = colours.as_chunks().0.to_vec(),
            (17, [packed, ..]) => of.packed = *packed,
            _ => {}
        }
    }
    let mut layers = Vec::new();
    while layers.len() < MOST_LAYERS {
        let (place, next) = file.place(at)?;
        at = next;
        if place == 0 {
            break;
        }
        layers.extend(Layer::read(file, place));
    }
    let shown = layer::shown(&layers);
    let mut out = vec![[0f32; 4]; of.size.0 * of.size.1];
    // The first is on top.
    for (n, strength) in shown.into_iter().rev() {
        layers[n].lay(&of, strength, &mut out);
    }
    let bytes = out
        .into_iter()
        .flat_map(|[r, g, b, a]| {
            let part = |v: f32| (v / a.max(1e-6) * 255.0).round().clamp(0.0, 255.0) as u8;
            [part(r), part(g), part(b), (a * 255.0).round() as u8]
        })
        .collect();
    let out = RgbaImage::from_raw(of.size.0 as u32, of.size.1 as u32, bytes)?;
    Some(DynamicImage::ImageRgba8(out))
}

fn precision_of(n: u32, version: u32) -> Precision {
    // Version 4 numbered them otherwise.
    let n = match (version, n) {
        (4, 0) => 150,
        (4, 1) => 250,
        (4, 2) => 300,
        (4, 3) => 500,
        (4, 4) => 600,
        _ => n,
    };
    Precision {
        bytes: match n {
            0..200 => 1,
            200..300 | 500..600 => 2,
            700.. => 8,
            _ => 4,
        },
        float: n >= 500,
        linear: n % 100 == 0,
    }
}

#[cfg(test)]
mod tests;
