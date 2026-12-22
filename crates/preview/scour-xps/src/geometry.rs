//! XPS geometry as SVG path data: the abbreviated syntax — SVG's own, but
//! for a leading `F0` or `F1` that says how it fills — and `PathGeometry`
//! written out as figures and segments.

use std::fmt::Write as _;

use roxmltree::Node;

/// A geometry made SVG: its path data, whether it fills by the nonzero
/// rule, and a transform of its own.
#[derive(Debug, Clone)]
pub(crate) struct Geometry {
    pub d: String,
    pub nonzero: bool,
    pub transform: Option<[f64; 6]>,
}

/// The abbreviated syntax; even-odd unless it says `F1`.
pub(crate) fn abbreviated(s: &str) -> Option<Geometry> {
    let mut d = String::new();
    let mut nonzero = false;
    let b = s.as_bytes();
    let mut i = 0;
    let mut first = true;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || c == b',' {
            i += 1;
            continue;
        }
        if first && (c == b'F' || c == b'f') {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            nonzero = b.get(j) == Some(&b'1');
            i = j + 1;
            first = false;
            continue;
        }
        first = false;
        if b"MmLlHhVvCcQqSsTtAaZz".contains(&c) {
            d.push(c as char);
            i += 1;
            continue;
        }
        let start = i;
        if c == b'+' || c == b'-' {
            i += 1;
        }
        let mut digits = false;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            digits |= b[i].is_ascii_digit();
            i += 1;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            i += 1;
            if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                i += 1;
            }
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        if !digits {
            return None;
        }
        let v: f64 = s[start..i].parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        if !d.is_empty() && !d.ends_with(|c: char| c.is_ascii_alphabetic()) {
            d.push(' ');
        }
        let _ = write!(d, "{v}");
    }
    (!d.is_empty()).then_some(Geometry {
        d,
        nonzero,
        transform: None,
    })
}

/// A `PathGeometry` element: its `Figures`, then its figures.
pub(crate) fn path_geometry(node: Node<'_, '_>) -> Option<Geometry> {
    let nonzero = node.attribute("FillRule") == Some("NonZero");
    let mut d = String::new();
    if let Some(figures) = node.attribute("Figures").and_then(abbreviated) {
        d.push_str(&figures.d);
    }
    for figure in node
        .children()
        .filter(|n| n.tag_name().name() == "PathFigure")
    {
        let Some((x, y)) = figure.attribute("StartPoint").and_then(point) else {
            continue;
        };
        let _ = write!(d, "M{x} {y}");
        for seg in figure.children().filter(Node::is_element) {
            let pts = || seg.attribute("Points").map(points).unwrap_or_default();
            match seg.tag_name().name() {
                "PolyLineSegment" => {
                    for (x, y) in pts() {
                        let _ = write!(d, "L{x} {y}");
                    }
                }
                "PolyBezierSegment" => {
                    for c in pts().as_chunks::<3>().0 {
                        let _ = write!(
                            d,
                            "C{} {} {} {} {} {}",
                            c[0].0, c[0].1, c[1].0, c[1].1, c[2].0, c[2].1
                        );
                    }
                }
                "PolyQuadraticBezierSegment" => {
                    for c in pts().as_chunks::<2>().0 {
                        let _ = write!(d, "Q{} {} {} {}", c[0].0, c[0].1, c[1].0, c[1].1);
                    }
                }
                "ArcSegment" => {
                    let (Some((x, y)), Some((rx, ry))) = (
                        seg.attribute("Point").and_then(point),
                        seg.attribute("Size").and_then(point),
                    ) else {
                        continue;
                    };
                    let angle = seg
                        .attribute("RotationAngle")
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let large = u8::from(seg.attribute("IsLargeArc") == Some("true"));
                    let sweep = u8::from(seg.attribute("SweepDirection") == Some("Clockwise"));
                    let _ = write!(d, "A{rx} {ry} {angle} {large} {sweep} {x} {y}");
                }
                _ => {}
            }
        }
        if figure.attribute("IsClosed") == Some("true") {
            d.push('Z');
        }
    }
    let transform = node.attribute("Transform").and_then(matrix).or_else(|| {
        node.children()
            .find(|n| n.tag_name().name() == "PathGeometry.Transform")
            .and_then(|p| {
                p.children()
                    .find(|n| n.tag_name().name() == "MatrixTransform")
            })
            .and_then(|m| m.attribute("Matrix"))
            .and_then(matrix)
    });
    (!d.is_empty()).then_some(Geometry {
        d,
        nonzero,
        transform,
    })
}

/// Numbers, by commas and spaces.
pub(crate) fn numbers(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .map_while(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}

pub(crate) fn point(s: &str) -> Option<(f64, f64)> {
    match numbers(s)[..] {
        [x, y, ..] => Some((x, y)),
        _ => None,
    }
}

fn points(s: &str) -> Vec<(f64, f64)> {
    numbers(s)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .collect()
}

/// `a,b,c,d,e,f`.
pub(crate) fn matrix(s: &str) -> Option<[f64; 6]> {
    match numbers(s)[..] {
        [a, b, c, d, e, f] => Some([a, b, c, d, e, f]),
        _ => None,
    }
}
