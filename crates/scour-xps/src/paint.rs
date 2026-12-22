//! XPS brushes as SVG paint: a solid colour, a gradient, a picture or a
//! drawing tiled as a pattern, or one laid once and clipped.

use std::fmt::Write as _;

use roxmltree::Node;

use crate::geometry;
use crate::package::resolve;
use crate::page::{Prop, Writer, num, transform_attr};

/// The largest picture carried into a page, in bytes of its file.
const MOST_PICTURE: usize = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub alpha: f64,
}

impl Color {
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// A brush laid once: what it draws in its viewbox's units, where that box
/// lands, and the brush's own transform.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub content: String,
    pub viewbox: [f64; 4],
    pub viewport: [f64; 4],
    pub transform: Option<[f64; 6]>,
    pub opacity: f64,
}

#[derive(Debug, Clone)]
pub(crate) enum Paint {
    None,
    Solid(Color),
    /// A gradient or a pattern in the page's defs.
    Url(u32),
    Picture(Picture),
}

impl Paint {
    /// The attributes that paint `what`, `fill` or `stroke`.
    pub fn attrs(&self, what: &str) -> String {
        match self {
            Paint::None | Paint::Picture(_) => format!(r#" {what}="none""#),
            Paint::Solid(c) => {
                let mut s = format!(r#" {what}="{}""#, c.hex());
                if c.alpha < 1.0 {
                    let _ = write!(s, r#" {what}-opacity="{}""#, num(c.alpha));
                }
                s
            }
            Paint::Url(id) => format!(r#" {what}="url(#p{id})""#),
        }
    }
}

/// `#RRGGBB`, `#AARRGGBB`, `sc#` in linear light, or a colour given in a
/// profile's channels.
pub(crate) fn color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16).ok()?;
        let (a, rgb) = match hex.len() {
            6 => (255, v),
            8 => (v >> 24, v & 0xFF_FFFF),
            3 => (255, {
                let (r, g, b) = ((v >> 8) & 15, (v >> 4) & 15, v & 15);
                ((r * 17) << 16) | ((g * 17) << 8) | (b * 17)
            }),
            _ => return None,
        };
        return Some(Color {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
            alpha: f64::from(a) / 255.0,
        });
    }
    if let Some(rest) = s.strip_prefix("sc#") {
        let v = geometry::numbers(rest);
        let (a, rgb) = match v.len() {
            3 => (1.0, &v[..]),
            4 => (v[0], &v[1..]),
            _ => return None,
        };
        let srgb = |l: f64| {
            let l = l.clamp(0.0, 1.0);
            let c = if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            (c * 255.0).round() as u8
        };
        return Some(Color {
            r: srgb(rgb[0]),
            g: srgb(rgb[1]),
            b: srgb(rgb[2]),
            alpha: a.clamp(0.0, 1.0),
        });
    }
    if let Some(rest) = s.strip_prefix("ContextColor") {
        // A profile's name, then alpha and the channels.
        let channels = rest
            .trim()
            .split_once(char::is_whitespace)
            .map_or("", |(_, c)| c);
        let v = geometry::numbers(channels);
        let byte = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        let (a, c) = v.split_first()?;
        let (r, g, b) = match c {
            [g] => (*g, *g, *g),
            [r, g, b] => (*r, *g, *b),
            [c, m, y, k, ..] => (
                (1.0 - c) * (1.0 - k),
                (1.0 - m) * (1.0 - k),
                (1.0 - y) * (1.0 - k),
            ),
            _ => return None,
        };
        return Some(Color {
            r: byte(r),
            g: byte(g),
            b: byte(b),
            alpha: a.clamp(0.0, 1.0),
        });
    }
    None
}

fn opacity_of(node: Node<'_, '_>) -> f64 {
    node.attribute("Opacity")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(1.0)
        .clamp(0.0, 1.0)
}

fn rect(s: Option<&str>) -> Option<[f64; 4]> {
    let v = geometry::numbers(s?);
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// `a` then `b`: the matrix that applies `a` first.
pub(crate) fn then(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

/// The matrix that lays `from` onto `to`.
fn box_to_box(from: [f64; 4], to: [f64; 4]) -> [f64; 6] {
    let sx = if from[2].abs() > 1e-9 {
        to[2] / from[2]
    } else {
        1.0
    };
    let sy = if from[3].abs() > 1e-9 {
        to[3] / from[3]
    } else {
        1.0
    };
    [sx, 0.0, 0.0, sy, to[0] - from[0] * sx, to[1] - from[1] * sy]
}

impl<'w, 'a, 'i> Writer<'w, 'a, 'i> {
    /// The paint of property `name`: its colour, or the brush it names.
    pub fn brush(&mut self, node: Node<'a, 'i>, name: &str) -> Paint {
        match self.prop(node, name) {
            None => Paint::None,
            Some(Prop::Text(t)) => color(t).map_or(Paint::None, Paint::Solid),
            Some(Prop::Element(b)) => self.brush_element(b),
        }
    }

    pub fn brush_element(&mut self, b: Node<'a, 'i>) -> Paint {
        let opacity = opacity_of(b);
        match b.tag_name().name() {
            "SolidColorBrush" => {
                b.attribute("Color")
                    .and_then(color)
                    .map_or(Paint::None, |mut c| {
                        c.alpha *= opacity;
                        Paint::Solid(c)
                    })
            }
            "LinearGradientBrush" | "RadialGradientBrush" => self.gradient(b, opacity),
            "ImageBrush" => {
                let Some(content) = b.attribute("ImageSource").and_then(|s| self.image(s)) else {
                    return Paint::None;
                };
                self.tiled(b, content, opacity)
            }
            "VisualBrush" => {
                let visual = match self.prop(b, "Visual") {
                    Some(Prop::Element(v)) => v,
                    _ => return Paint::None,
                };
                let saved = std::mem::take(&mut self.body);
                self.visual(visual);
                let content = std::mem::replace(&mut self.body, saved);
                if content.is_empty() {
                    return Paint::None;
                }
                self.tiled(b, content, opacity)
            }
            _ => Paint::None,
        }
    }

    fn gradient(&mut self, b: Node<'a, 'i>, opacity: f64) -> Paint {
        let stops_node = b
            .children()
            .find(|n| n.tag_name().name().ends_with(".GradientStops"))
            .unwrap_or(b);
        let mut stops: Vec<(f64, Color)> = stops_node
            .children()
            .filter(|n| n.tag_name().name() == "GradientStop")
            .filter_map(|s| {
                let c = color(s.attribute("Color")?)?;
                let at = s
                    .attribute("Offset")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .unwrap_or(0.0);
                Some((at, c))
            })
            .collect();
        if stops.is_empty() {
            return Paint::None;
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.len() == 1 {
            let mut c = stops[0].1;
            c.alpha *= opacity;
            return Paint::Solid(c);
        }
        let spread = match b.attribute("SpreadMethod") {
            Some("Reflect") => "reflect",
            Some("Repeat") => "repeat",
            _ => "pad",
        };
        let mut transform = self.brush_transform(b);
        let id = self.id();
        let head = if b.tag_name().name() == "LinearGradientBrush" {
            let (x1, y1) = b
                .attribute("StartPoint")
                .and_then(geometry::point)
                .unwrap_or((0.0, 0.0));
            let (x2, y2) = b
                .attribute("EndPoint")
                .and_then(geometry::point)
                .unwrap_or((1.0, 1.0));
            format!(
                r#"<linearGradient id="p{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}" spreadMethod="{spread}""#,
                num(x1),
                num(y1),
                num(x2),
                num(y2)
            )
        } else {
            let (cx, cy) = b
                .attribute("Center")
                .and_then(geometry::point)
                .unwrap_or((0.5, 0.5));
            let (fx, fy) = b
                .attribute("GradientOrigin")
                .and_then(geometry::point)
                .unwrap_or((cx, cy));
            let number = |n: &str| {
                b.attribute(n)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
            };
            let rx = number("RadiusX").unwrap_or(0.5);
            let ry = number("RadiusY").unwrap_or(rx);
            // An ellipse is a circle of RadiusX squeezed upright about the
            // centre; the focus is written in the circle's space.
            let k = ry / rx;
            let squeeze = [1.0, 0.0, 0.0, k, 0.0, cy - cy * k];
            transform = Some(match transform {
                Some(t) => then(squeeze, t),
                None => squeeze,
            });
            let fy = cy + (fy - cy) / k;
            format!(
                r#"<radialGradient id="p{id}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" r="{}" fx="{}" fy="{}" spreadMethod="{spread}""#,
                num(cx),
                num(cy),
                num(rx),
                num(fx),
                num(fy)
            )
        };
        self.defs.push_str(&head);
        if let Some(t) = transform {
            let attr = transform_attr(Some(t)).replace(" transform=", " gradientTransform=");
            self.defs.push_str(&attr);
        }
        self.defs.push('>');
        for (at, c) in &stops {
            let _ = write!(
                self.defs,
                r#"<stop offset="{}" stop-color="{}""#,
                num(at.clamp(0.0, 1.0)),
                c.hex()
            );
            let a = c.alpha * opacity;
            if a < 1.0 {
                let _ = write!(self.defs, r#" stop-opacity="{}""#, num(a));
            }
            self.defs.push_str("/>");
        }
        self.defs
            .push_str(if b.tag_name().name() == "LinearGradientBrush" {
                "</linearGradient>"
            } else {
                "</radialGradient>"
            });
        Paint::Url(id)
    }

    fn brush_transform(&self, b: Node<'a, 'i>) -> Option<[f64; 6]> {
        match self.prop(b, "Transform")? {
            Prop::Text(t) => geometry::matrix(t),
            Prop::Element(m) => m.attribute("Matrix").and_then(geometry::matrix),
        }
    }

    /// A picture or drawing brush: laid once, or tiled as a pattern.
    fn tiled(&mut self, b: Node<'a, 'i>, content: String, opacity: f64) -> Paint {
        let (Some(viewbox), Some(viewport)) =
            (rect(b.attribute("Viewbox")), rect(b.attribute("Viewport")))
        else {
            return Paint::None;
        };
        if viewport[2].abs() < 1e-9 || viewport[3].abs() < 1e-9 {
            return Paint::None;
        }
        let picture = Picture {
            content,
            viewbox,
            viewport,
            transform: self.brush_transform(b),
            opacity,
        };
        let (fx, fy) = match b.attribute("TileMode") {
            Some("Tile") => (false, false),
            Some("FlipX") => (true, false),
            Some("FlipY") => (false, true),
            Some("FlipXY") => (true, true),
            _ => return Paint::Picture(picture),
        };
        let [x, y, w, h] = viewport;
        let id = self.id();
        let (tw, th) = (if fx { 2.0 * w } else { w }, if fy { 2.0 * h } else { h });
        let _ = write!(
            self.defs,
            r#"<pattern id="p{id}" patternUnits="userSpaceOnUse" patternContentUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}"{}>"#,
            num(x),
            num(y),
            num(tw),
            num(th),
            transform_attr(picture.transform).replace(" transform=", " patternTransform=")
        );
        if opacity < 1.0 {
            let _ = write!(self.defs, r#"<g opacity="{}">"#, num(opacity));
        }
        // The tile's own origin is the pattern's; a flipped copy is the tile
        // mirrored about the edge it shares with the first.
        let place = then(box_to_box(viewbox, viewport), [1.0, 0.0, 0.0, 1.0, -x, -y]);
        let copies: &[(bool, bool)] = match (fx, fy) {
            (false, false) => &[(false, false)],
            (true, false) => &[(false, false), (true, false)],
            (false, true) => &[(false, false), (false, true)],
            (true, true) => &[(false, false), (true, false), (false, true), (true, true)],
        };
        for &(mx, my) in copies {
            let mirror = [
                if mx { -1.0 } else { 1.0 },
                0.0,
                0.0,
                if my { -1.0 } else { 1.0 },
                if mx { 2.0 * w } else { 0.0 },
                if my { 2.0 * h } else { 0.0 },
            ];
            let _ = write!(
                self.defs,
                "<g{}>{}</g>",
                transform_attr(Some(then(place, mirror))),
                picture.content
            );
        }
        if opacity < 1.0 {
            self.defs.push_str("</g>");
        }
        self.defs.push_str("</pattern>");
        Paint::Url(id)
    }

    /// A brush laid once, drawn where the clip around it allows.
    pub fn picture(&mut self, p: &Picture) {
        let clip = self.id();
        let [x, y, w, h] = p.viewport;
        let _ = write!(
            self.defs,
            r#"<clipPath id="c{clip}" clipPathUnits="userSpaceOnUse"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>"#,
            num(x.min(x + w)),
            num(y.min(y + h)),
            num(w.abs()),
            num(h.abs())
        );
        let _ = write!(self.body, "<g{}", transform_attr(p.transform));
        if p.opacity < 1.0 {
            let _ = write!(self.body, r#" opacity="{}""#, num(p.opacity));
        }
        let _ = write!(
            self.body,
            r#"><g clip-path="url(#c{clip})"><g{}>{}</g></g></g>"#,
            transform_attr(Some(box_to_box(p.viewbox, p.viewport))),
            p.content
        );
    }

    /// A picture part made an `<image>` defined once on the page; what draws
    /// it, in its own units — a 96th of an inch at the resolution it states.
    fn image(&mut self, source: &str) -> Option<String> {
        let source = source.trim();
        // `{ColorConvertedBitmap picture profile}`: the picture.
        let source = match source.strip_prefix("{ColorConvertedBitmap") {
            Some(rest) => rest.trim_end_matches('}').split_whitespace().next()?,
            None => source,
        };
        let part = resolve(&self.part, source);
        if !self.images.contains_key(&part) {
            let made = self
                .doc
                .package
                .read(&part)
                .and_then(|bytes| picture_of(&bytes));
            let made = made.map(|(href, w, h)| {
                let id = self.id();
                let _ = write!(
                    self.defs,
                    r#"<image id="i{id}" width="{}" height="{}" preserveAspectRatio="none" href="{href}"/>"#,
                    num(w),
                    num(h)
                );
                id
            });
            self.images.insert(part.clone(), made);
        }
        let id = (*self.images.get(&part)?)?;
        Some(format!(r##"<use href="#i{id}"/>"##))
    }
}

/// A picture as a data URL, and its width and height in 96ths of an inch.
fn picture_of(bytes: &[u8]) -> Option<(String, f64, f64)> {
    if bytes.len() > MOST_PICTURE {
        return None;
    }
    let ((w, h), (dx, dy), mime, data): (_, _, _, std::borrow::Cow<'_, [u8]>) =
        if bytes.starts_with(b"\x89PNG") {
            (png_size(bytes)?, png_dpi(bytes), "image/png", bytes.into())
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            let (size, dpi) = jpeg_info(bytes)?;
            (size, dpi, "image/jpeg", bytes.into())
        } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            let (w, h, rgba, dpi) = tiff_rgba(bytes)?;
            ((w, h), dpi, "image/png", encode(w, h, &rgba)?.into())
        } else {
            return None;
        };
    let dpi = |d: f64| if d.is_finite() && d > 1.0 { d } else { 96.0 };
    let width = f64::from(w) * 96.0 / dpi(dx);
    let height = f64::from(h) * 96.0 / dpi(dy);
    Some((data_url(mime, &data), width, height))
}

fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

/// A PNG's `pHYs`, in dots to the inch; 96 where it says none.
fn png_dpi(b: &[u8]) -> (f64, f64) {
    let mut at = 8;
    while at + 8 <= b.len() {
        let Some(len) = b
            .get(at..at + 4)
            .and_then(|s| s.try_into().ok())
            .map(u32::from_be_bytes)
        else {
            break;
        };
        let kind = &b[at + 4..at + 8];
        if kind == b"pHYs"
            && let Some(d) = b.get(at + 8..at + 17)
            && d[8] == 1
        {
            let x = f64::from(u32::from_be_bytes([d[0], d[1], d[2], d[3]])) * 0.0254;
            let y = f64::from(u32::from_be_bytes([d[4], d[5], d[6], d[7]])) * 0.0254;
            return (x, y);
        }
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        at = at.saturating_add(12 + len as usize);
    }
    (96.0, 96.0)
}

/// A JPEG's size from its frame header, and its JFIF density.
fn jpeg_info(b: &[u8]) -> Option<((u32, u32), (f64, f64))> {
    let mut at = 2;
    let mut dpi = (96.0, 96.0);
    while at + 4 <= b.len() {
        if b[at] != 0xFF {
            return None;
        }
        let marker = b[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
        let seg = b.get(at + 4..at + 2 + len)?;
        match marker {
            0xE0 if seg.starts_with(b"JFIF\0") && seg.len() >= 12 => {
                let x = f64::from(u16::from_be_bytes([seg[8], seg[9]]));
                let y = f64::from(u16::from_be_bytes([seg[10], seg[11]]));
                dpi = match seg[7] {
                    1 => (x, y),
                    2 => (x * 2.54, y * 2.54),
                    _ => dpi,
                };
            }
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) && seg.len() >= 5 => {
                let h = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
                let w = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
                return (w > 0 && h > 0).then_some(((w, h), dpi));
            }
            0xD9 | 0xDA => return None,
            _ => {}
        }
        at += 2 + len;
    }
    None
}

/// A TIFF's first picture as straight RGBA, for the colour types pictures
/// use, and its resolution.
fn tiff_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>, (f64, f64))> {
    use tiff::ColorType as C;
    use tiff::decoder::DecodingResult as D;
    let mut d = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = d.dimensions().ok()?;
    if u64::from(w) * u64::from(h) > 64 << 20 {
        return None;
    }
    let color = d.colortype().ok()?;
    let resolution = |d: &mut tiff::decoder::Decoder<_>, tag| match d.get_tag(tag).ok()? {
        tiff::decoder::ifd::Value::Rational(n, m) if m > 0 => Some(f64::from(n) / f64::from(m)),
        _ => None,
    };
    let cm = d.get_tag_u32(tiff::tags::Tag::ResolutionUnit).ok() == Some(3);
    let scale = if cm { 2.54 } else { 1.0 };
    let dpi = (
        resolution(&mut d, tiff::tags::Tag::XResolution).map_or(96.0, |v| v * scale),
        resolution(&mut d, tiff::tags::Tag::YResolution).map_or(96.0, |v| v * scale),
    );
    let bytes: Vec<u8> = match d.read_image().ok()? {
        D::U8(v) => v,
        D::U16(v) => v.iter().map(|s| (s >> 8) as u8).collect(),
        _ => return None,
    };
    let rgba: Vec<u8> = match color {
        C::Gray(8 | 16) => bytes.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        C::GrayA(8 | 16) => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        C::RGB(8 | 16) => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        C::RGBA(8 | 16) => bytes,
        C::CMYK(8 | 16) => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let k = 255 - u16::from(p[3]);
                let ch = |c: u8| ((255 - u16::from(c)) * k / 255) as u8;
                [ch(p[0]), ch(p[1]), ch(p[2]), 255]
            })
            .collect(),
        _ => return None,
    };
    (rgba.len() == w as usize * h as usize * 4).then_some((w, h, rgba, dpi))
}

fn encode(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut wr = enc.write_header().ok()?;
    wr.write_image_data(rgba).ok()?;
    wr.finish().ok()?;
    Some(out)
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 32);
    let _ = write!(out, "data:{mime};base64,");
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
