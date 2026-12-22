//! The SVG being written: its elements, the definitions they point at
//! (clips, patterns, gradients), and the clip each is drawn under.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::xform::Xform;

/// The most SVG written: past it, what is left of the metafile is dropped.
const MOST: usize = 64 << 20;

/// One shape a drawing is clipped to; a clip is every one of them at once.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClipPart {
    pub d: String,
    pub evenodd: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Svg {
    body: String,
    defs: String,
    next: u32,
    /// The clip groups now open, innermost last, by the clip-path id each
    /// opened with.
    open: Vec<u32>,
    /// The parts' clip-path ids, by the part.
    clips: HashMap<(String, bool), u32>,
    /// What the open groups were opened for.
    open_for: u64,
    pub full: bool,
    /// Whether anything was drawn: a file of EMF+ alone draws nothing.
    pub drawn: bool,
    /// Where what was drawn reaches, in the output's units: where a
    /// metafile says nothing of its size, this is it.
    pub reach: Reach,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Reach {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Default for Reach {
    fn default() -> Self {
        Reach {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        }
    }
}

impl Reach {
    pub fn add(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.x0 = self.x0.min(x);
            self.y0 = self.y0.min(y);
            self.x1 = self.x1.max(x);
            self.y1 = self.y1.max(y);
        }
    }

    pub fn is_some(&self) -> bool {
        self.x1 >= self.x0 && self.y1 >= self.y0
    }
}

impl Svg {
    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn room(&mut self) -> bool {
        if self.body.len() + self.defs.len() > MOST {
            self.full = true;
        }
        !self.full
    }

    /// Opens the groups `clip` draws under, `version` naming it: the same
    /// version is the same clip, and nothing is reopened.
    pub fn clip(&mut self, version: u64, clip: &[ClipPart]) {
        if version == self.open_for {
            return;
        }
        for _ in self.open.drain(..) {
            self.body.push_str("</g>");
        }
        self.open_for = version;
        for part in clip {
            let key = (part.d.clone(), part.evenodd);
            let id = match self.clips.get(&key) {
                Some(&id) => id,
                None => {
                    let id = self.id();
                    let _ = write!(
                        self.defs,
                        r#"<clipPath id="c{id}" clipPathUnits="userSpaceOnUse"><path d="{}" clip-rule="{}"/></clipPath>"#,
                        part.d,
                        rule(part.evenodd)
                    );
                    self.clips.insert(key, id);
                    id
                }
            };
            let _ = write!(self.body, r#"<g clip-path="url(#c{id})">"#);
            self.open.push(id);
        }
    }

    /// A definition — a pattern, a gradient — by the id it was given.
    pub fn define(&mut self, def: &str) {
        if self.room() {
            self.defs.push_str(def);
        }
    }

    /// An element, written as it is.
    pub fn element(&mut self, element: &str) {
        if self.room() {
            self.body.push_str(element);
            self.drawn = true;
        }
    }

    /// The document: `view` the part of the drawing shown, `size` its size
    /// in CSS pixels.
    pub fn finish(mut self, view: [f64; 4], size: (f64, f64)) -> String {
        for _ in self.open.drain(..) {
            self.body.push_str("</g>");
        }
        let mut out = String::with_capacity(self.body.len() + self.defs.len() + 300);
        let _ = write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="{} {} {} {}">"#,
            num(size.0),
            num(size.1),
            num(view[0]),
            num(view[1]),
            num(view[2]),
            num(view[3]),
        );
        if !self.defs.is_empty() {
            out.push_str("<defs>");
            out.push_str(&self.defs);
            out.push_str("</defs>");
        }
        out.push_str(&self.body);
        out.push_str("</svg>");
        out
    }
}

pub(crate) fn rule(evenodd: bool) -> &'static str {
    if evenodd { "evenodd" } else { "nonzero" }
}

/// A number as SVG wants it: no more than three decimals, no trailing zeros.
pub(crate) fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() && r.abs() < 1e15 {
        return format!("{}", r as i64);
    }
    let mut s = format!("{r:.3}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".into() } else { s }
}

pub(crate) fn matrix(m: &Xform) -> String {
    format!(
        "matrix({} {} {} {} {} {})",
        num6(m.a),
        num6(m.b),
        num6(m.c),
        num6(m.d),
        num(m.e),
        num(m.f)
    )
}

/// A matrix's scale and turn want more than three decimals: a metafile in
/// twips is drawn at 1/15 of its units.
fn num6(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let mut s = format!("{v:.6}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".into() } else { s }
}

pub(crate) fn color(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Text as XML holds it: its five escapes, and no control character, which
/// XML 1.0 has no way to write.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push(' '),
            c if (c as u32) < 0x20 || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// A path's `d`, built from points already where they are drawn.
#[derive(Debug, Default, Clone)]
pub(crate) struct PathData {
    pub d: String,
    /// Where the figure now open started, for a close.
    start: Option<(f64, f64)>,
    pub last: Option<(f64, f64)>,
}

impl PathData {
    pub fn is_empty(&self) -> bool {
        self.d.is_empty()
    }

    pub fn move_to(&mut self, p: (f64, f64)) {
        let _ = write!(self.d, "M{} {}", num(p.0), num(p.1));
        self.start = Some(p);
        self.last = Some(p);
    }

    /// A line on from where the path is, or a start if it is nowhere.
    pub fn line_to(&mut self, p: (f64, f64)) {
        if self.last.is_none() {
            self.move_to(p);
            return;
        }
        let _ = write!(self.d, "L{} {}", num(p.0), num(p.1));
        self.last = Some(p);
    }

    pub fn cubic_to(&mut self, c1: (f64, f64), c2: (f64, f64), p: (f64, f64)) {
        if self.last.is_none() {
            self.move_to(c1);
        }
        let _ = write!(
            self.d,
            "C{} {} {} {} {} {}",
            num(c1.0),
            num(c1.1),
            num(c2.0),
            num(c2.1),
            num(p.0),
            num(p.1)
        );
        self.last = Some(p);
    }

    pub fn close(&mut self) {
        if self.last.is_some() {
            self.d.push('Z');
            self.last = self.start;
        }
    }

    /// Another path after this one: a figure it does not start goes on with
    /// the one open here.
    pub fn append(&mut self, other: &PathData) {
        self.d.push_str(&other.d);
        if other.start.is_some() {
            self.start = other.start;
        }
        if other.last.is_some() {
            self.last = other.last;
        }
    }
}
