//! A laid out page as an SVG: the page's size in points, white beneath,
//! fills first so text stands on them, then text, pictures and lines in the
//! order they were laid.

use std::fmt::Write as _;

use crate::layout::{Op, Page};

/// A number as short as it can be said to a hundredth of a point.
fn n(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML 1.0 has no place for the other controls.
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
}

pub fn page(p: &Page) -> String {
    let (w, h) = (n(p.width), n(p.height));
    let mut s = String::with_capacity(16 * 1024);
    let _ = write!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="#ffffff"/>"##
    );
    for op in p.ops.iter().filter(|o| matches!(o, Op::Fill { .. })) {
        if let Op::Fill { x, y, w, h, color } = op {
            let _ = write!(
                s,
                r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{color}"/>"#,
                n(*x),
                n(*y),
                n(*w),
                n(*h)
            );
        }
    }
    for op in &p.ops {
        match op {
            Op::Fill { .. } => {}
            Op::Text {
                x,
                y,
                text,
                family,
                style,
            } => {
                let _ = write!(s, r#"<text x="{}" y="{}" font-family=""#, n(*x), n(*y));
                // Quoted for a name with spaces; a quote in it would end it.
                s.push('\'');
                escape(&family.replace('\'', ""), &mut s);
                s.push('\'');
                let _ = write!(s, r#"" font-size="{}""#, n(style.size));
                if style.bold {
                    s.push_str(r#" font-weight="bold""#);
                }
                if style.italic {
                    s.push_str(r#" font-style="italic""#);
                }
                if style.color != "#000000" {
                    let _ = write!(s, r#" fill="{}""#, style.color);
                }
                s.push_str(r#" xml:space="preserve">"#);
                escape(text, &mut s);
                s.push_str("</text>");
            }
            Op::Image { x, y, w, h, uri } => {
                let _ = write!(
                    s,
                    r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" xlink:href="{uri}"/>"#,
                    n(*x),
                    n(*y),
                    n(*w),
                    n(*h)
                );
            }
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                let _ = write!(
                    s,
                    r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{color}" stroke-width="{}"/>"#,
                    n(*x1),
                    n(*y1),
                    n(*x2),
                    n(*y2),
                    n(*width)
                );
            }
        }
    }
    s.push_str("</svg>\n");
    s
}
