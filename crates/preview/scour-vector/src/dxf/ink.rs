//! What a drawing has drawn, held until its size is known, then written as
//! SVG: every line of one colour as one path, fills under them, text over.

use std::fmt::Write as _;

use crate::Drawing;
use crate::svg::{color, escape, num};

/// Points kept, and the longer side of what is written.
const MOST_POINTS: usize = 3_000_000;
const MOST_WORDS: usize = 20_000;
const SIDE: f64 = 1600.0;
const PEN: f64 = 1.5;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Line,
    Fill,
    /// A pattern's lines, as the tint they make from afar.
    Tint,
}

struct Shape {
    kind: Kind,
    colour: [u8; 3],
    from: usize,
    to: usize,
    /// More of the shape before it: a hole in a fill.
    more: bool,
}

pub(super) struct Word {
    pub at: (f64, f64),
    /// Its baseline's direction, as long as a letter is high.
    pub along: (f64, f64),
    pub anchor: &'static str,
    pub text: String,
    pub colour: [u8; 3],
}

#[derive(Default)]
pub(super) struct Ink {
    points: Vec<(f64, f64)>,
    shapes: Vec<Shape>,
    words: Vec<Word>,
}

impl Ink {
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty() && self.words.is_empty()
    }

    pub fn full(&self) -> bool {
        self.points.len() >= MOST_POINTS
    }

    pub fn shape(&mut self, kind: Kind, colour: [u8; 3], points: &[(f64, f64)], more: bool) {
        let good = points.iter().all(|p| p.0.is_finite() && p.1.is_finite());
        if points.is_empty() || !good || self.points.len() + points.len() > MOST_POINTS {
            return;
        }
        let from = self.points.len();
        self.points.extend_from_slice(points);
        self.shapes.push(Shape {
            kind,
            colour,
            from,
            to: self.points.len(),
            more,
        });
    }

    pub fn word(&mut self, word: Word) {
        let good = [word.at.0, word.at.1, word.along.0, word.along.1];
        if self.words.len() < MOST_WORDS && good.iter().all(|v| v.is_finite()) {
            self.words.push(word);
        }
    }

    /// What is to be seen: all of it, unless a few things lie so far from the
    /// rest that the rest would be a dot.
    fn view(&self) -> Option<[f64; 4]> {
        let words = self.words.iter().flat_map(|w| {
            // As wide as its letters, roughly, so a caption is not cut.
            let n = w.text.chars().count() as f64 * 0.6;
            let end = (w.at.0 + w.along.0 * n, w.at.1 + w.along.1 * n);
            let start = (w.at.0 - w.along.0 * n, w.at.1 - w.along.1 * n);
            match w.anchor {
                "start" => [w.at, end],
                "end" => [start, w.at],
                _ => [w.at, w.at],
            }
        });
        let all: Vec<(f64, f64)> = self.points.iter().copied().chain(words).collect();
        let span = |of: fn(&(f64, f64)) -> f64| -> Option<(f64, f64)> {
            let mut v: Vec<f64> = all.iter().map(of).collect();
            v.sort_unstable_by(f64::total_cmp);
            let (first, last) = (*v.first()?, *v.last()?);
            let (low, high) = (v[v.len() / 50], v[v.len() - 1 - v.len() / 50]);
            let most = (high - low) * 0.25;
            if v.len() > 100 && last - first > (high - low) * 8.0 && high > low {
                return Some((first.max(low - most), last.min(high + most)));
            }
            Some((first, last))
        };
        let (x0, x1) = span(|p| p.0)?;
        let (y0, y1) = span(|p| p.1)?;
        Some([x0, y0, x1, y1])
    }

    pub fn svg(&self) -> Option<Drawing> {
        let [x0, y0, x1, y1] = self.view()?;
        let long = (x1 - x0).max(y1 - y0);
        let scale = if long > 0.0 { SIDE / long } else { 1.0 };
        let edge = SIDE * 0.02;
        let (w, h) = (
            (x1 - x0) * scale + edge * 2.0,
            (y1 - y0) * scale + edge * 2.0,
        );
        // Up in the drawing is up on the page.
        let put = |p: (f64, f64)| ((p.0 - x0) * scale + edge, (y1 - p.1) * scale + edge);
        let mut out = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}"><rect width="100%" height="100%" fill="white"/>"#,
            num(w),
            num(h)
        );
        self.fills(&mut out, &put);
        self.lines(&mut out, &put, (w, h));
        self.written(&mut out, &put, scale);
        out.push_str("</svg>");
        Some(Drawing {
            svg: out,
            width: w,
            height: h,
        })
    }

    fn fills(&self, out: &mut String, put: &impl Fn((f64, f64)) -> (f64, f64)) {
        let mut open = false;
        for s in self.shapes.iter().filter(|s| s.kind != Kind::Line) {
            if !(s.more && open) {
                if open {
                    out.push_str("\"/>");
                }
                let tint = if s.kind == Kind::Tint {
                    " fill-opacity=\"0.16\""
                } else {
                    ""
                };
                let _ = write!(
                    out,
                    r#"<path fill="{}"{tint} fill-rule="evenodd" d=""#,
                    color(s.colour)
                );
                open = true;
            }
            path(out, &self.points[s.from..s.to], put);
            out.push('Z');
        }
        if open {
            out.push_str("\"/>");
        }
    }

    fn lines(&self, out: &mut String, put: &impl Fn((f64, f64)) -> (f64, f64), (w, h): (f64, f64)) {
        let mut order: Vec<&Shape> = self
            .shapes
            .iter()
            .filter(|s| s.kind == Kind::Line)
            .collect();
        order.sort_by_key(|s| s.colour);
        for same in order.chunk_by(|a, b| a.colour == b.colour) {
            let _ = write!(
                out,
                r#"<path fill="none" stroke="{}" stroke-width="{PEN}" stroke-linecap="round" stroke-linejoin="round" d=""#,
                color(same[0].colour)
            );
            for s in same {
                let points = &self.points[s.from..s.to];
                let seen = points.iter().any(|&p| {
                    let (x, y) = put(p);
                    (-w..w * 2.0).contains(&x) && (-h..h * 2.0).contains(&y)
                });
                if seen {
                    path(out, points, put);
                }
            }
            out.push_str("\"/>");
        }
    }

    fn written(&self, out: &mut String, put: &impl Fn((f64, f64)) -> (f64, f64), scale: f64) {
        for w in &self.words {
            let size = w.along.0.hypot(w.along.1) * scale;
            // Too small to be letters.
            if size < 2.0 {
                continue;
            }
            let (x, y) = put(w.at);
            let turn = -w.along.1.atan2(w.along.0).to_degrees();
            // A letter's height here is a capital's, not the font's.
            let _ = write!(
                out,
                r#"<text x="{0}" y="{1}" transform="rotate({2} {0} {1})" font-family="Arial, Helvetica, sans-serif" font-size="{3}" text-anchor="{4}" fill="{5}">{6}</text>"#,
                num(x),
                num(y),
                num(turn),
                num(size * 1.35),
                w.anchor,
                color(w.colour),
                escape(&w.text)
            );
        }
    }
}

/// `points` as a path, those that would fall on the last left out.
fn path(out: &mut String, points: &[(f64, f64)], put: &impl Fn((f64, f64)) -> (f64, f64)) {
    let mut last = put(points[0]);
    let _ = write!(out, "M{} {}", num(last.0), num(last.1));
    for (n, &p) in points.iter().enumerate().skip(1) {
        let p = put(p);
        let near = (p.0 - last.0).abs() < 0.3 && (p.1 - last.1).abs() < 0.3;
        // Its end is kept, so a thing too small to have a size is a dot.
        if !near || n + 1 == points.len() {
            let _ = write!(out, "L{} {}", num(p.0), num(p.1));
            last = p;
        }
    }
}
