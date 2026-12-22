//! A font a document carries — obfuscated, as XPS embeds them, or not —
//! and its glyphs: which draws a character, how far it advances, and its
//! outline as an SVG path in the font's own units, y up.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

pub(crate) use ttf_parser::Face;

pub(crate) struct Font {
    data: Vec<u8>,
    index: u32,
    /// Units to the em.
    pub units: f64,
    outlines: RefCell<HashMap<u16, Option<Rc<str>>>>,
}

impl Font {
    pub fn new(name: &str, mut data: Vec<u8>, index: u32) -> Option<Font> {
        if name.to_ascii_lowercase().ends_with(".odttf") || Face::parse(&data, index).is_err() {
            deobfuscate(name, &mut data);
        }
        let units = f64::from(Face::parse(&data, index).ok()?.units_per_em().max(1));
        Some(Font {
            data,
            index,
            units,
            outlines: RefCell::default(),
        })
    }

    pub fn face(&self) -> Option<Face<'_>> {
        Face::parse(&self.data, self.index).ok()
    }

    /// The glyph that draws `c`: by a Unicode table, or by a symbol font's,
    /// whose characters lie from U+F000.
    pub fn glyph(face: &Face<'_>, c: char) -> Option<u16> {
        if let Some(g) = face.glyph_index(c) {
            return Some(g.0);
        }
        let code = c as u32;
        let symbol = if code < 0x100 { 0xF000 | code } else { code };
        face.tables()
            .cmap?
            .subtables
            .into_iter()
            .filter(|s| s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0)
            .find_map(|s| s.glyph_index(symbol))
            .map(|g| g.0)
    }

    /// How far glyph `g` advances, in the font's units.
    pub fn advance(face: &Face<'_>, g: u16) -> f64 {
        f64::from(face.glyph_hor_advance(ttf_parser::GlyphId(g)).unwrap_or(0))
    }

    /// Glyph `g`'s outline, in the font's units, y up; None for one that
    /// draws nothing, a space.
    pub fn outline(&self, face: &Face<'_>, g: u16) -> Option<Rc<str>> {
        if let Some(known) = self.outlines.borrow().get(&g) {
            return known.clone();
        }
        let mut d = Outline(String::new());
        let drawn = face.outline_glyph(ttf_parser::GlyphId(g), &mut d).is_some() && !d.0.is_empty();
        let made: Option<Rc<str>> = drawn.then(|| Rc::from(d.0.as_str()));
        self.outlines.borrow_mut().insert(g, made.clone());
        made
    }
}

struct Outline(String);

fn n(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "M{} {}", n(x), n(y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "L{} {}", n(x), n(y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(self.0, "Q{} {} {} {}", n(x1), n(y1), n(x), n(y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(
            self.0,
            "C{} {} {} {} {} {}",
            n(x1),
            n(y1),
            n(x2),
            n(y2),
            n(x),
            n(y)
        );
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

/// An embedded font's first 32 bytes are XORed with the GUID its part is
/// named by, read as 16 bytes and taken last first (XPS 9.1.7.3).
fn deobfuscate(name: &str, data: &mut [u8]) {
    let file = name.rsplit('/').next().unwrap_or(name);
    let hex: Vec<u8> = file
        .chars()
        .filter_map(|c| c.to_digit(16))
        .map(|d| d as u8)
        .take(32)
        .collect();
    if hex.len() < 32 || data.len() < 32 {
        return;
    }
    let key: Vec<u8> = hex.chunks(2).map(|p| p[0] * 16 + p[1]).collect();
    for i in 0..16 {
        data[i] ^= key[15 - i];
        data[i + 16] ^= key[15 - i];
    }
}
