//! A FixedPage made an SVG: canvases as groups, paths as paths, glyph runs
//! as the outlines of their font's glyphs, each defined once on the page and
//! used where it is drawn.

use std::collections::HashMap;
use std::fmt::Write as _;

use roxmltree::Node;

use crate::font::Font;
use crate::geometry::{self, Geometry};
use crate::package::{self, resolve};
use crate::paint::{self, Paint};
use crate::{Document, PageRef};

/// The most an SVG page holds; past it, what is drawn is the page.
const MOST_SVG: usize = 64 << 20;
/// How deep canvases nest before the rest is left out.
const MOST_DEPTH: usize = 64;
/// The most glyphs of one run.
const MOST_GLYPHS: usize = 20_000;

/// A Letter page, when nothing says the size.
const LETTER: (f64, f64) = (816.0, 1056.0);

pub(crate) struct Writer<'w, 'a, 'i> {
    pub doc: &'w mut Document,
    /// The page's part, what its names are read beside.
    pub part: String,
    pub resources: HashMap<String, Node<'a, 'i>>,
    pub body: String,
    pub defs: String,
    next: u32,
    /// Pictures by part, each an `<image>` defined once on the page.
    pub images: HashMap<String, Option<u32>>,
    glyphs: HashMap<(String, u16), u32>,
    /// How deep drawing brushes nest, each drawing the next.
    visuals: usize,
}

pub(crate) fn draw(doc: &mut Document, page: &PageRef) -> Option<String> {
    let bytes = doc.package.read(&page.part)?;
    let text = package::text(&bytes)?;
    let xml = roxmltree::Document::parse(&text).ok()?;
    let root = xml.root_element();
    let number = |name: &str| {
        root.attribute(name)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| *v > 0.0)
    };
    let size = number("Width")
        .zip(number("Height"))
        .or(page.size)
        .unwrap_or(LETTER);
    // Dictionaries kept in parts of their own, read before anything is
    // drawn so their elements live as long as the page's.
    let remote: Vec<String> = root
        .descendants()
        .filter(|n| n.tag_name().name() == "ResourceDictionary")
        .filter_map(|n| n.attribute("Source"))
        .map(|s| resolve(&page.part, s))
        .collect();
    let texts: Vec<String> = remote
        .iter()
        .filter_map(|part| doc.package.read(part).and_then(|b| package::text(&b)))
        .collect();
    let dictionaries: Vec<roxmltree::Document<'_>> = texts
        .iter()
        .filter_map(|t| roxmltree::Document::parse(t).ok())
        .collect();
    let mut resources = HashMap::new();
    for d in &dictionaries {
        keyed(d.root_element(), &mut resources);
    }
    for dict in root
        .descendants()
        .filter(|n| n.tag_name().name() == "ResourceDictionary")
    {
        keyed(dict, &mut resources);
    }
    let mut w = Writer {
        doc,
        part: page.part.clone(),
        resources,
        body: String::new(),
        defs: String::new(),
        next: 0,
        images: HashMap::new(),
        glyphs: HashMap::new(),
        visuals: 0,
    };
    w.children(root, 0);
    Some(document(size, &w.defs, &w.body))
}

/// A page with nothing on it, for one that could not be drawn.
pub(crate) fn blank(size: Option<(f64, f64)>) -> String {
    document(size.unwrap_or(LETTER), "", "")
}

fn document(size: (f64, f64), defs: &str, body: &str) -> String {
    let (w, h) = (num(size.0.min(1e5)), num(size.1.min(1e5)));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="#ffffff"/><defs>{defs}</defs>{body}</svg>"##
    )
}

/// A dictionary's entries, by their `x:Key`.
fn keyed<'a, 'i>(dict: Node<'a, 'i>, into: &mut HashMap<String, Node<'a, 'i>>) {
    for entry in dict.children().filter(Node::is_element) {
        if let Some(key) = entry.attributes().find(|a| a.name() == "Key") {
            into.insert(key.value().to_owned(), entry);
        }
    }
}

/// What a property is: written in its attribute, or an element of its own
/// (`Path.Fill`), or a resource the attribute names.
pub(crate) enum Prop<'a, 'i> {
    Text(&'a str),
    Element(Node<'a, 'i>),
}

impl<'w, 'a, 'i> Writer<'w, 'a, 'i> {
    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    pub fn full(&self) -> bool {
        self.body.len() + self.defs.len() > MOST_SVG
    }

    /// Property `name` of `node`.
    pub fn prop(&self, node: Node<'a, 'i>, name: &str) -> Option<Prop<'a, 'i>> {
        if let Some(v) = node.attribute(name) {
            let v = v.trim();
            if let Some(key) = v
                .strip_prefix("{StaticResource")
                .and_then(|r| r.strip_suffix('}'))
            {
                return self.resources.get(key.trim()).copied().map(Prop::Element);
            }
            return Some(Prop::Text(v));
        }
        let element = format!("{}.{name}", node.tag_name().name());
        node.children()
            .find(|n| n.tag_name().name() == element)
            .and_then(|p| p.children().find(Node::is_element))
            .map(Prop::Element)
    }

    fn transform(&self, node: Node<'a, 'i>, name: &str) -> Option<[f64; 6]> {
        match self.prop(node, name)? {
            Prop::Text(t) => geometry::matrix(t),
            Prop::Element(m) => m.attribute("Matrix").and_then(geometry::matrix),
        }
    }

    pub fn geometry(&self, node: Node<'a, 'i>, name: &str) -> Option<Geometry> {
        match self.prop(node, name)? {
            Prop::Text(t) => geometry::abbreviated(t),
            Prop::Element(g) if g.tag_name().name() == "PathGeometry" => geometry::path_geometry(g),
            Prop::Element(_) => None,
        }
    }

    /// A clip path of `g`, by its id.
    pub fn clip_of(&mut self, g: &Geometry) -> u32 {
        let id = self.id();
        let _ = write!(
            self.defs,
            r#"<clipPath id="c{id}" clipPathUnits="userSpaceOnUse"><path d="{}" clip-rule="{}"{}/></clipPath>"#,
            g.d,
            rule(g.nonzero),
            transform_attr(g.transform)
        );
        id
    }

    /// What every element may have: a transform, a clip, an opacity. A group
    /// is opened for them when there are any; whether one was.
    fn open(&mut self, node: Node<'a, 'i>) -> bool {
        let transform = self.transform(node, "RenderTransform");
        let clip = self.geometry(node, "Clip").map(|g| self.clip_of(&g));
        let opacity = node
            .attribute("Opacity")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|o| (0.0..1.0).contains(o));
        let mask = self.mask(node);
        if transform.is_none() && clip.is_none() && opacity.is_none() && mask.is_none() {
            return false;
        }
        self.body.push_str("<g");
        self.body.push_str(&transform_attr(transform));
        if let Some(c) = clip {
            let _ = write!(self.body, r#" clip-path="url(#c{c})""#);
        }
        if let Some(o) = opacity {
            let _ = write!(self.body, r#" opacity="{}""#, num(o));
        }
        if let Some(m) = mask {
            let _ = write!(self.body, r#" mask="url(#m{m})""#);
        }
        self.body.push('>');
        true
    }

    /// An `OpacityMask`: the brush's alpha, over as far as anything is drawn.
    fn mask(&mut self, node: Node<'a, 'i>) -> Option<u32> {
        let brush = match self.prop(node, "OpacityMask")? {
            Prop::Element(b) => self.brush_element(b),
            Prop::Text(t) => Paint::Solid(paint::color(t)?),
        };
        let inner = match &brush {
            Paint::None => return None,
            Paint::Picture(p) => {
                let saved = std::mem::take(&mut self.body);
                self.picture(p);
                std::mem::replace(&mut self.body, saved)
            }
            other => format!(
                r#"<rect x="-100000" y="-100000" width="200000" height="200000"{}/>"#,
                other.attrs("fill")
            ),
        };
        let id = self.id();
        let _ = write!(
            self.defs,
            r#"<mask id="m{id}" mask-type="alpha" maskUnits="userSpaceOnUse" x="-100000" y="-100000" width="200000" height="200000">{inner}</mask>"#
        );
        Some(id)
    }

    fn close(&mut self, opened: bool) {
        if opened {
            self.body.push_str("</g>");
        }
    }

    fn children(&mut self, parent: Node<'a, 'i>, depth: usize) {
        for child in parent.children().filter(Node::is_element) {
            if self.full() || depth > MOST_DEPTH {
                return;
            }
            self.element(child, depth);
        }
    }

    fn element(&mut self, node: Node<'a, 'i>, depth: usize) {
        match node.tag_name().name() {
            "Canvas" => {
                let opened = self.open(node);
                self.children(node, depth + 1);
                self.close(opened);
            }
            "Path" => self.path(node),
            "Glyphs" => self.glyphs(node),
            _ => {}
        }
    }

    /// A drawing brush's visual, drawn where the body is.
    pub fn visual(&mut self, node: Node<'a, 'i>) {
        self.visuals += 1;
        if self.visuals <= MOST_DEPTH {
            self.element(node, 1);
        }
        self.visuals -= 1;
    }

    fn path(&mut self, node: Node<'a, 'i>) {
        let Some(g) = self.geometry(node, "Data") else {
            return;
        };
        let fill = self.brush(node, "Fill");
        let stroke = self.brush(node, "Stroke");
        if matches!((&fill, &stroke), (Paint::None, Paint::None)) {
            return;
        }
        let opened = self.open(node);
        let shaped = g.transform.is_some();
        if shaped {
            let _ = write!(self.body, "<g{}>", transform_attr(g.transform));
        }
        let stroke_attrs = self.stroke(node, &stroke);
        if let Paint::Picture(p) = &fill {
            let clip = self.clip_of(&Geometry {
                transform: None,
                ..g.clone()
            });
            let _ = write!(self.body, r#"<g clip-path="url(#c{clip})">"#);
            self.picture(p);
            self.body.push_str("</g>");
            if let Some(s) = stroke_attrs {
                let _ = write!(self.body, r#"<path d="{}" fill="none"{s}/>"#, g.d);
            }
        } else {
            let _ = write!(
                self.body,
                r#"<path d="{}"{} fill-rule="{}"{}/>"#,
                g.d,
                fill.attrs("fill"),
                rule(g.nonzero),
                stroke_attrs.unwrap_or_default()
            );
        }
        if shaped {
            self.body.push_str("</g>");
        }
        self.close(opened);
    }

    /// A path's stroke: its paint, width, dashes, caps and joins.
    fn stroke(&self, node: Node<'a, 'i>, paint: &Paint) -> Option<String> {
        if matches!(paint, Paint::None | Paint::Picture(_)) {
            return None;
        }
        let number = |name: &str| {
            node.attribute(name)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let width = number("StrokeThickness").unwrap_or(1.0).max(0.0);
        let mut s = paint.attrs("stroke");
        let _ = write!(s, r#" stroke-width="{}""#, num(width));
        let cap = match node
            .attribute("StrokeStartLineCap")
            .or(node.attribute("StrokeEndLineCap"))
        {
            Some("Round" | "Triangle") => "round",
            Some("Square") => "square",
            _ => "butt",
        };
        let join = match node.attribute("StrokeLineJoin") {
            Some("Round") => "round",
            Some("Bevel") => "bevel",
            _ => "miter",
        };
        let _ = write!(
            s,
            r#" stroke-linecap="{cap}" stroke-linejoin="{join}" stroke-miterlimit="{}""#,
            num(number("StrokeMiterLimit").unwrap_or(10.0).max(1.0))
        );
        if let Some(dashes) = node.attribute("StrokeDashArray").map(geometry::numbers)
            && dashes.iter().any(|d| *d > 0.0)
            && width > 0.0
        {
            let list: Vec<String> = dashes.iter().map(|d| num(d.max(0.0) * width)).collect();
            let _ = write!(s, r#" stroke-dasharray="{}""#, list.join(" "));
            if let Some(off) = number("StrokeDashOffset") {
                let _ = write!(s, r#" stroke-dashoffset="{}""#, num(off * width));
            }
        }
        Some(s)
    }

    fn glyphs(&mut self, node: Node<'a, 'i>) {
        let Some(uri) = node.attribute("FontUri") else {
            return;
        };
        let part = resolve(&self.part, uri);
        let Some(font) = self.doc.font(&part) else {
            return;
        };
        let Some(face) = font.face() else {
            return;
        };
        let number = |name: &str| {
            node.attribute(name)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let (Some(size), Some(x), Some(y)) = (
            number("FontRenderingEmSize"),
            number("OriginX"),
            number("OriginY"),
        ) else {
            return;
        };
        if size <= 0.0 {
            return;
        }
        let rtl = node
            .attribute("BidiLevel")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(0)
            % 2
            == 1;
        let unicode = node.attribute("UnicodeString").unwrap_or("");
        let unicode = unicode.strip_prefix("{}").unwrap_or(unicode);
        let placed = place(
            &font,
            &face,
            node.attribute("Indices").unwrap_or(""),
            unicode,
            size,
            (x, y),
            rtl,
        );
        if placed.is_empty() {
            return;
        }
        let simulated = node.attribute("StyleSimulations").unwrap_or("None");
        let italic = simulated.contains("Italic");
        let bold = simulated.contains("Bold");
        let fill = self.brush(node, "Fill");
        if matches!(fill, Paint::None) {
            return;
        }
        let opened = self.open(node);
        let s = size / font.units;
        let shear = if italic { 0.2 * s } else { 0.0 };
        let mut uses = String::new();
        let mut reach = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (g, gx, gy) in placed {
            let Some(outline) = font.outline(&face, g) else {
                continue;
            };
            let id = match self.glyphs.get(&(part.clone(), g)) {
                Some(&id) => id,
                None => {
                    let id = self.id();
                    let _ = write!(self.defs, r#"<path id="g{id}" d="{outline}"/>"#);
                    self.glyphs.insert((part.clone(), g), id);
                    id
                }
            };
            let _ = write!(
                uses,
                r##"<use href="#g{id}" transform="matrix({} 0 {} {} {} {})"/>"##,
                num6(s),
                num6(shear),
                num6(-s),
                num(gx),
                num(gy)
            );
            reach = [
                reach[0].min(gx),
                reach[1].min(gy),
                reach[2].max(gx),
                reach[3].max(gy),
            ];
            if self.full() {
                break;
            }
        }
        if !uses.is_empty() {
            match &fill {
                Paint::Solid(color) => {
                    let _ = write!(self.body, r#"<g{}"#, fill.attrs("fill"));
                    if bold {
                        // Outlines widened by a hundredth of the em each side.
                        let _ = write!(
                            self.body,
                            r#" stroke="{}" stroke-width="{}" stroke-linejoin="round""#,
                            color.hex(),
                            num(font.units * 0.02)
                        );
                    }
                    let _ = write!(self.body, ">{uses}</g>");
                }
                // Any other brush is painted through the glyphs as a clip.
                other => {
                    let clip = self.id();
                    let _ = write!(
                        self.defs,
                        r#"<clipPath id="c{clip}" clipPathUnits="userSpaceOnUse">{uses}</clipPath>"#
                    );
                    let _ = write!(self.body, r#"<g clip-path="url(#c{clip})">"#);
                    if let Paint::Picture(p) = other {
                        self.picture(p);
                    } else {
                        let _ = write!(
                            self.body,
                            r#"<rect x="{}" y="{}" width="{}" height="{}"{}/>"#,
                            num(reach[0] - size),
                            num(reach[1] - 1.5 * size),
                            num(reach[2] - reach[0] + 3.0 * size),
                            num(reach[3] - reach[1] + 3.0 * size),
                            other.attrs("fill")
                        );
                    }
                    self.body.push_str("</g>");
                }
            }
        }
        self.close(opened);
    }
}

/// One entry of `Indices`: a cluster's characters and glyphs, the glyph,
/// its advance and offsets in hundredths of the em.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Entry {
    pub cluster: Option<(usize, usize)>,
    pub glyph: Option<u16>,
    pub advance: Option<f64>,
    pub u: f64,
    pub v: f64,
}

pub(crate) fn entries(indices: &str) -> Vec<Entry> {
    if indices.trim().is_empty() {
        return Vec::new();
    }
    indices
        .split(';')
        .map(|raw| {
            let mut e = Entry::default();
            let mut rest = raw.trim();
            if let Some(open) = rest.strip_prefix('(')
                && let Some((inside, after)) = open.split_once(')')
            {
                let mut it = inside.split(':').map(|v| v.trim().parse::<usize>().ok());
                if let (Some(Some(c)), Some(Some(g))) = (it.next(), it.next()) {
                    e.cluster = Some((c.max(1), g.max(1)));
                }
                rest = after.trim();
            }
            let fields: Vec<&str> = rest.split(',').map(str::trim).collect();
            let field = |i: usize| {
                fields
                    .get(i)
                    .filter(|f| !f.is_empty())
                    .and_then(|f| f.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
            };
            e.glyph = fields.first().and_then(|f| f.parse::<u16>().ok());
            e.advance = field(1);
            e.u = field(2).unwrap_or(0.0);
            e.v = field(3).unwrap_or(0.0);
            e
        })
        .collect()
}

/// Where each glyph of a run lies: its glyph and its origin on the page,
/// as XPS places them — an advance and offsets where `Indices` gives them,
/// the font's own where not, leftward in a right-to-left run.
pub(crate) fn place(
    font: &Font,
    face: &crate::font::Face<'_>,
    indices: &str,
    unicode: &str,
    size: f64,
    origin: (f64, f64),
    rtl: bool,
) -> Vec<(u16, f64, f64)> {
    let list = entries(indices);
    let mut entries = list.into_iter();
    let mut chars = unicode.chars();
    let (mut x, y) = origin;
    let em = |hundredths: f64| hundredths * size / 100.0;
    let mut out = Vec::new();
    loop {
        let entry = entries.next();
        let more_chars = !chars.as_str().is_empty();
        if entry.is_none() && !more_chars {
            break;
        }
        let (codes, count) = entry.and_then(|e| e.cluster).unwrap_or((1, 1));
        let mut c = None;
        for _ in 0..codes {
            if let Some(ch) = chars.next() {
                c = c.or(Some(ch));
            }
        }
        let mut current = entry;
        for k in 0..count {
            if k > 0 {
                current = entries.next();
            }
            let e = current.unwrap_or_default();
            let glyph = e
                .glyph
                .or_else(|| c.and_then(|c| Font::glyph(face, c)))
                .unwrap_or(0);
            let own = Font::advance(face, glyph) / font.units * 100.0;
            let advance = e.advance.unwrap_or(own);
            let u = if rtl { -own - e.u } else { e.u };
            out.push((glyph, x + em(u), y - em(e.v)));
            x += if rtl { -em(advance) } else { em(advance) };
            if out.len() >= MOST_GLYPHS {
                return out;
            }
        }
    }
    out
}

pub(crate) fn rule(nonzero: bool) -> &'static str {
    if nonzero { "nonzero" } else { "evenodd" }
}

pub(crate) fn transform_attr(m: Option<[f64; 6]>) -> String {
    m.map(|m| {
        format!(
            r#" transform="matrix({} {} {} {} {} {})""#,
            num6(m[0]),
            num6(m[1]),
            num6(m[2]),
            num6(m[3]),
            num(m[4]),
            num(m[5])
        )
    })
    .unwrap_or_default()
}

/// A number to three places, as short as it can be written.
pub(crate) fn num(v: f64) -> String {
    trim(format!("{:.3}", if v.is_finite() { v } else { 0.0 }))
}

/// To six places: a scale, where three would bend a large drawing.
pub(crate) fn num6(v: f64) -> String {
    trim(format!("{:.6}", if v.is_finite() { v } else { 0.0 }))
}

fn trim(s: String) -> String {
    let t = s.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" || t.is_empty() {
        "0".to_owned()
    } else {
        t.to_owned()
    }
}
