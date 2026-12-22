//! One thing drawn: its kind, and the pairs that say how.

use super::colour::Hue;
use super::pairs::Pairs;
use crate::xform::Xform;

/// Pairs kept of one: a hatch or a spline of more is drawn as far as that.
const MOST: usize = 400_000;

pub(super) struct Entity<'a> {
    pub kind: &'a str,
    pub pairs: Vec<(i32, &'a str)>,
}

impl<'a> Entity<'a> {
    /// The next one, `pairs` left before the one after.
    pub fn next(pairs: &mut Pairs<'a>) -> Option<Entity<'a>> {
        let kind = loop {
            if let (0, kind) = pairs.next()? {
                break kind.trim();
            }
        };
        let mut e = Entity {
            kind,
            pairs: Vec::new(),
        };
        loop {
            let before = *pairs;
            match pairs.next() {
                Some((0, _)) => {
                    *pairs = before;
                    return Some(e);
                }
                // What a program keeps for itself follows what is everyone's.
                Some((1000.., _)) => {}
                Some(pair) if e.pairs.len() < MOST => e.pairs.push(pair),
                Some(_) => {}
                None => return Some(e),
            }
        }
    }

    pub fn text(&self, code: i32) -> Option<&'a str> {
        self.pairs.iter().find(|p| p.0 == code).map(|p| p.1.trim())
    }

    pub fn num(&self, code: i32) -> Option<f64> {
        number(self.text(code)?)
    }

    pub fn int(&self, code: i32) -> Option<i32> {
        self.text(code)?.parse().ok()
    }

    /// The point whose x is `code`: its y is ten on.
    pub fn point(&self, code: i32) -> Option<(f64, f64)> {
        Some((self.num(code)?, self.num(code + 10).unwrap_or(0.0)))
    }

    /// Every point whose x is `code`, in order.
    pub fn points(&self, code: i32) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        for &(c, v) in &self.pairs {
            if c == code {
                out.push((number(v).unwrap_or(0.0), 0.0));
            } else if c == code + 10
                && let Some(last) = out.last_mut()
            {
                last.1 = number(v).unwrap_or(0.0);
            }
        }
        out
    }

    pub fn hue(&self) -> Hue {
        let whole = self.int(420).map(|c| {
            let [_, r, g, b] = (c as u32).to_be_bytes();
            [r, g, b]
        });
        Hue::of(whole, self.int(62))
    }

    /// The plane it is drawn on, seen from above: a mirrored block's faces
    /// down, a wall's front stands up.
    pub fn plane(&self) -> Xform {
        let n = [
            self.num(210).unwrap_or(0.0),
            self.num(220).unwrap_or(0.0),
            self.num(230).unwrap_or(1.0),
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len.is_nan() || len < 1e-9 || (n[0] == 0.0 && n[1] == 0.0 && n[2] > 0.0) {
            return Xform::ID;
        }
        let n = n.map(|v| v / len);
        // The format's own rule for the axes of a plane from what it faces.
        let across = if n[0].abs() < 1.0 / 64.0 && n[1].abs() < 1.0 / 64.0 {
            [n[2], 0.0, -n[0]]
        } else {
            [-n[1], n[0], 0.0]
        };
        let long = (across[0] * across[0] + across[1] * across[1] + across[2] * across[2]).sqrt();
        let x = across.map(|v| v / long);
        let y = [n[1] * x[2] - n[2] * x[1], n[2] * x[0] - n[0] * x[2]];
        let z = self.num(30).or(self.num(38)).unwrap_or(0.0);
        Xform {
            a: x[0],
            b: x[1],
            c: y[0],
            d: y[1],
            e: n[0] * z,
            f: n[1] * z,
        }
    }
}

pub(super) fn number(text: &str) -> Option<f64> {
    text.trim().parse().ok().filter(|v: &f64| v.is_finite())
}
