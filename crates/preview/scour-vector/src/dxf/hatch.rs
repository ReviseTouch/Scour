//! A hatch: its outlines, each a line of many points or edges end to end,
//! filled where it is solid and tinted where it is a pattern.

use std::f64::consts::TAU;

use super::entity::{Entity, number};
use super::ink::{Ink, Kind};
use super::shapes::{arc, bulged, curve};
use crate::xform::Xform;

type Point = (f64, f64);

/// The pairs in turn: what each says depends on those before it.
struct Turn<'a, 'b> {
    pairs: &'b [(i32, &'a str)],
}

impl Turn<'_, '_> {
    /// The next pair of this number, what is before it passed over.
    fn find(&mut self, code: i32) -> Option<f64> {
        let at = self.pairs.iter().position(|p| p.0 == code)?;
        let value = number(self.pairs[at].1);
        self.pairs = &self.pairs[at + 1..];
        value
    }

    /// The next pair, if it is of this number.
    fn maybe(&mut self, code: i32) -> Option<f64> {
        let (first, rest) = self.pairs.split_first()?;
        if first.0 != code {
            return None;
        }
        self.pairs = rest;
        number(first.1)
    }

    fn count(&mut self, code: i32) -> Option<usize> {
        Some(self.find(code)?.clamp(0.0, 100_000.0) as usize)
    }

    fn point(&mut self, code: i32) -> Option<Point> {
        Some((self.find(code)?, self.find(code + 10)?))
    }

    fn outline(&mut self) -> Option<Vec<Point>> {
        if self.find(92)? as i64 & 2 != 0 {
            let has_arcs = self.find(72)? != 0.0;
            self.find(73)?;
            let mut points = Vec::new();
            for _ in 0..self.count(93)? {
                let p = self.point(10)?;
                let bulge = has_arcs.then(|| self.maybe(42)).flatten();
                points.push((p, bulge.unwrap_or(0.0)));
            }
            return Some(bulged(&points, true));
        }
        let mut out = Vec::new();
        for _ in 0..self.count(93)? {
            match self.find(72)? as i64 {
                1 => out.extend([self.point(10)?, self.point(11)?]),
                2 => {
                    let c = self.point(10)?;
                    let r = self.find(40)?;
                    out.extend(self.turned(c, (r, 0.0), (0.0, r))?);
                }
                3 => {
                    let c = self.point(10)?;
                    let long = self.point(11)?;
                    let ratio = self.find(40)?;
                    out.extend(self.turned(c, long, (-long.1 * ratio, long.0 * ratio))?);
                }
                4 => out.extend(self.curved()?),
                _ => return None,
            }
        }
        Some(out)
    }

    /// An arc's edge: from, to, and whether it goes forward.
    fn turned(&mut self, c: Point, long: Point, short: Point) -> Option<Vec<Point>> {
        let from = self.find(50)?.to_radians();
        let to = self.find(51)?.to_radians();
        if self.find(73)? != 0.0 {
            return Some(arc(c, long, short, from, to));
        }
        // Backward, its angles are counted the other way.
        let mut back = arc(c, long, short, TAU - to, TAU - from);
        back.reverse();
        Some(back)
    }

    fn curved(&mut self) -> Option<Vec<Point>> {
        let degree = self.count(94)?.clamp(1, 11);
        let weighted = self.find(73)? != 0.0;
        let (knots, frame) = (self.count(95)?, self.count(96)?);
        let knots: Vec<f64> = (0..knots).map_while(|_| self.find(40)).collect();
        let mut weights = Vec::new();
        let mut points = Vec::new();
        for _ in 0..frame {
            points.push(self.point(10)?);
            if weighted {
                weights.push(self.maybe(42).unwrap_or(1.0));
            }
        }
        curve(&points, &knots, &weights, degree).or(Some(points))
    }
}

pub(super) fn draw(e: &Entity, at: &Xform, colour: [u8; 3], ink: &mut Ink) {
    let kind = if e.int(70) == Some(1) {
        Kind::Fill
    } else {
        Kind::Tint
    };
    let mut turn = Turn { pairs: &e.pairs };
    let mut more = false;
    for _ in 0..turn.count(91).unwrap_or(0) {
        let Some(outline) = turn.outline() else {
            break;
        };
        let placed: Vec<Point> = outline.iter().map(|p| at.apply(p.0, p.1)).collect();
        if !placed.is_empty() {
            ink.shape(kind, colour, &placed, more);
            more = true;
        }
    }
}
