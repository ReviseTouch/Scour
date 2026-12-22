//! A 3D model as its triangles: read from the files printers, scanners and
//! modelling programs write — STL, Wavefront OBJ, PLY, OFF, 3MF, glTF and
//! 3D Studio's 3DS — measured, and drawn as a picture lit from above, seen
//! from in front and to one side, the way a file manager shows one.
//!
//! Every reader takes the file's bytes and nothing else: what a file names
//! beside it (a glTF's `.bin`, an OBJ's `.mtl`) is said, not read.

mod draw;
mod gltf;
mod measure;
mod obj;
mod off;
mod ply;
mod stl;
mod studio;
mod threemf;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

pub use draw::{Picture, draw};
pub use measure::Measure;

/// A model's colour where its file gives none: a cool grey, light enough for
/// its shading to show, dark enough to stand off a white page.
pub const CLAY: [u8; 3] = [172, 180, 192];

/// The most triangles read, and the most corners; past either a model is
/// drawn from what was read, and says so.
pub const MOST_TRIANGLES: usize = 4 << 20;
pub const MOST_VERTICES: usize = 4 << 20;

/// Which of a model's axes points up: Z for what is printed and built, Y
/// for what is animated and shown on a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Up {
    Y,
    #[default]
    Z,
}

/// A model read: its corners after every placement the file gives, its
/// triangles, and what the file says of itself.
#[derive(Debug, Default, Clone)]
pub struct Model {
    pub vertices: Vec<[f32; 3]>,
    /// By their corners. None at all is a cloud of points.
    pub triangles: Vec<[u32; 3]>,
    /// A colour for each triangle — for a cloud, each point — or none.
    pub colours: Vec<[u8; 3]>,
    pub up: Up,
    /// What kind of file it is: "binary STL", "glTF 2.0 (binary)".
    pub kind: String,
    /// The name it gives itself.
    pub name: Option<String>,
    /// The unit its lengths are in, when it says.
    pub unit: Option<&'static str>,
    /// What else it says, a label and its value, in order.
    pub facts: Vec<(&'static str, String)>,
    /// What it holds that was not read: a mesh compressed, a buffer in
    /// another file.
    pub unread: Vec<String>,
    /// It was read only up to [`MOST_TRIANGLES`] or [`MOST_VERTICES`].
    pub cut: bool,
}

/// The model in `bytes`, by the extension its file has.
pub fn read(bytes: &[u8], extension: &str) -> Result<Model, String> {
    let mut model = match extension.to_ascii_lowercase().as_str() {
        "stl" => stl::read(bytes),
        "obj" => obj::read(bytes),
        "ply" => ply::read(bytes),
        "off" => off::read(bytes),
        "3mf" => threemf::read(bytes),
        "gltf" | "glb" => gltf::read(bytes),
        "3ds" => studio::read(bytes),
        other => Err(format!("{other} is not a model read here")),
    }?;
    model.settle();
    Ok(model)
}

impl Model {
    fn new(kind: &str, up: Up) -> Model {
        Model {
            kind: kind.to_owned(),
            up,
            ..Model::default()
        }
    }

    /// A cloud of points, with no triangles between them.
    pub fn is_cloud(&self) -> bool {
        self.triangles.is_empty()
    }

    /// The smallest box around every corner a triangle uses (every point of
    /// a cloud), in the file's own axes.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        let mut take = |p: &[f32; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        };
        if self.is_cloud() {
            self.vertices.iter().for_each(&mut take);
        } else {
            for t in &self.triangles {
                for &i in t {
                    take(&self.vertices[i as usize]);
                }
            }
        }
        (lo[0] <= hi[0]).then_some((lo, hi))
    }

    /// What a reader left untidy made right, so nothing after it checks:
    /// corners that are not numbers become the origin, and a triangle
    /// naming a corner there is not, or one corner twice, goes; colours that
    /// do not match what they colour go too.
    fn settle(&mut self) {
        for p in &mut self.vertices {
            if p.iter().any(|v| !v.is_finite()) {
                *p = [0.0; 3];
            }
        }
        let n = self.vertices.len() as u32;
        let colours = std::mem::take(&mut self.colours);
        let coloured = colours.len() == self.triangles.len();
        let mut kept_colours = Vec::new();
        let mut kept = Vec::with_capacity(self.triangles.len());
        for (k, t) in self.triangles.iter().enumerate() {
            if t.iter().all(|&i| i < n) && t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                kept.push(*t);
                if coloured {
                    kept_colours.push(colours[k]);
                }
            }
        }
        self.triangles = kept;
        self.colours = if self.triangles.is_empty() {
            if colours.len() == self.vertices.len() {
                colours
            } else {
                Vec::new()
            }
        } else {
            kept_colours
        };
    }
}

/// Corners kept once each, by their exact position: STL writes each
/// triangle's three anew, and a model is only measured closed when its
/// triangles share them.
#[derive(Debug, Default)]
pub(crate) struct Welder {
    seen: HashMap<[u32; 3], u32>,
    pub vertices: Vec<[f32; 3]>,
}

impl Welder {
    pub fn add(&mut self, p: [f32; 3]) -> Option<u32> {
        // -0 and 0 are the same place.
        let key = p.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        if let Some(&i) = self.seen.get(&key) {
            return Some(i);
        }
        if self.vertices.len() >= MOST_VERTICES {
            return None;
        }
        let i = self.vertices.len() as u32;
        self.vertices.push(p);
        self.seen.insert(key, i);
        Some(i)
    }
}

/// A polygon's corners as triangles fanned from its first.
pub(crate) fn fan(corners: &[u32], out: &mut Vec<[u32; 3]>) {
    for k in 1..corners.len().saturating_sub(1) {
        out.push([corners[0], corners[k], corners[k + 1]]);
    }
}

/// A number written in a text file.
pub(crate) fn number(word: &[u8]) -> Option<f32> {
    std::str::from_utf8(word).ok()?.parse::<f32>().ok()
}

/// A colour channel written as 0 to 1, or as 0 to 255 by a file that says
/// its colours in bytes.
pub(crate) fn channel(v: f64, bytes: bool) -> u8 {
    if bytes {
        v.clamp(0.0, 255.0) as u8
    } else {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// Bytes written in base64, as a `data:` URI carries them.
pub(crate) fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A length for people: a few figures, no trailing zeros.
/// A count with its thousands apart: 1,234,567.
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn length(v: f64) -> String {
    let a = v.abs();
    let decimals = if a >= 1000.0 {
        0
    } else if a >= 100.0 {
        1
    } else if a >= 1.0 {
        2
    } else {
        4
    };
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}
