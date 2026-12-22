//! Lines, arcs and curves, each made the points it passes through.

use std::f64::consts::TAU;

use super::entity::Entity;
use super::ink::{Ink, Kind};
use super::{hatch, words};
use crate::xform::Xform;

/// A whole turn's pieces.
const TURN: f64 = 72.0;

type Point = (f64, f64);

pub(super) fn draw(e: &Entity, vertices: &[Entity], at: &Xform, colour: [u8; 3], ink: &mut Ink) {
    let mut line = |points: &[Point], at: &Xform| {
        let placed: Vec<Point> = points.iter().map(|p| at.apply(p.0, p.1)).collect();
        ink.shape(Kind::Line, colour, &placed, false);
    };
    // Some lie on a plane of their own, others in the drawing's space.
    let on_plane = || e.plane().then(at);
    match e.kind {
        "LINE" => {
            if let (Some(a), Some(b)) = (e.point(10), e.point(11)) {
                line(&[a, b], at);
            }
        }
        "POINT" => {
            if let Some(p) = e.point(10) {
                line(&[p, p], at);
            }
        }
        "CIRCLE" | "ARC" => {
            let (Some(c), Some(r)) = (e.point(10), e.num(40)) else {
                return;
            };
            let (from, to) = match e.kind {
                "ARC" => (
                    e.num(50).unwrap_or(0.0).to_radians(),
                    e.num(51).unwrap_or(360.0).to_radians(),
                ),
                _ => (0.0, TAU),
            };
            line(&arc(c, (r, 0.0), (0.0, r), from, to), &on_plane());
        }
        "ELLIPSE" => {
            let (Some(c), Some(long)) = (e.point(10), e.point(11)) else {
                return;
            };
            let ratio = e.num(40).unwrap_or(1.0) * if e.num(230) < Some(0.0) { -1.0 } else { 1.0 };
            let short = (-long.1 * ratio, long.0 * ratio);
            let (from, to) = (e.num(41).unwrap_or(0.0), e.num(42).unwrap_or(TAU));
            line(&arc(c, long, short, from, to), at);
        }
        "LWPOLYLINE" => {
            let mut points: Vec<(Point, f64)> = Vec::new();
            for &(code, value) in &e.pairs {
                let v = super::entity::number(value).unwrap_or(0.0);
                match (code, points.last_mut()) {
                    (10, _) => points.push(((v, 0.0), 0.0)),
                    (20, Some(p)) => p.0.1 = v,
                    (42, Some(p)) => p.1 = v,
                    _ => {}
                }
            }
            line(
                &bulged(&points, e.int(70).unwrap_or(0) & 1 == 1),
                &on_plane(),
            );
        }
        "POLYLINE" => older(e, vertices, |points, flat| {
            line(points, &if flat { on_plane() } else { *at });
        }),
        "SPLINE" => line(&spline(e), at),
        "LEADER" => line(&e.points(10), at),
        "MLINE" => line(&e.points(11), at),
        "3DFACE" => {
            let corner = |n| e.point(n);
            if let (Some(a), Some(b), Some(c)) = (corner(10), corner(11), corner(12)) {
                line(&[a, b, c, corner(13).unwrap_or(c), a], at);
            }
        }
        "SOLID" | "TRACE" => {
            let at = on_plane();
            let corners: Vec<Point> = [10, 11, 13, 12]
                .iter()
                .filter_map(|&n| e.point(n))
                .map(|p| at.apply(p.0, p.1))
                .collect();
            ink.shape(Kind::Fill, colour, &corners, false);
        }
        "HATCH" => hatch::draw(e, &on_plane(), colour, ink),
        "TEXT" | "ATTRIB" | "MTEXT" => words::draw(e, at, colour, ink),
        _ => {}
    }
}

/// Part of a turn about `c`, `long` and `short` its two half axes; the turn
/// is always forward.
pub(super) fn arc(c: Point, long: Point, short: Point, from: f64, to: f64) -> Vec<Point> {
    let mut sweep = (to - from) % TAU;
    if sweep <= 1e-9 {
        sweep += TAU;
    }
    let n = (sweep / TAU * TURN).ceil().max(2.0);
    if !n.is_finite() {
        return Vec::new();
    }
    (0..=n as usize)
        .map(|i| {
            let (sin, cos) = (from + sweep * i as f64 / n).sin_cos();
            (
                c.0 + long.0 * cos + short.0 * sin,
                c.1 + long.1 * cos + short.1 * sin,
            )
        })
        .collect()
}

/// A line of many points, some of its parts arcs: each point says how far
/// the way to the next bulges, the tangent of a quarter of its turn.
pub(super) fn bulged(points: &[(Point, f64)], closed: bool) -> Vec<Point> {
    let mut out = Vec::with_capacity(points.len() + 1);
    for (n, &(p, bulge)) in points.iter().enumerate() {
        out.push(p);
        let next = match points.get(n + 1) {
            Some(q) => q.0,
            None if closed => points[0].0,
            None => break,
        };
        if bulge.abs() > 1e-6 {
            let turn = 4.0 * bulge.atan();
            let steps = (turn.abs() / TAU * TURN).ceil().max(2.0) as usize;
            let (dx, dy) = (next.0 - p.0, next.1 - p.1);
            // The centre, across from the middle of the way.
            let off = (1.0 - bulge * bulge) / (4.0 * bulge);
            let c = (p.0 + dx / 2.0 - dy * off, p.1 + dy / 2.0 + dx * off);
            let (rx, ry) = (p.0 - c.0, p.1 - c.1);
            for i in 1..steps {
                let (sin, cos) = (turn * i as f64 / steps as f64).sin_cos();
                out.push((c.0 + rx * cos - ry * sin, c.1 + rx * sin + ry * cos));
            }
        }
    }
    if closed && let Some(&first) = out.first() {
        out.push(first);
    }
    out
}

/// The older line of many points; or a net, or faces between points.
fn older(e: &Entity, vertices: &[Entity], mut line: impl FnMut(&[Point], bool)) {
    let flags = e.int(70).unwrap_or(0);
    let point = |v: &Entity| v.point(10).unwrap_or_default();
    if flags & 64 != 0 {
        // Points first, then faces by their numbers, a hidden edge's negative.
        let (faces, points): (Vec<&Entity>, Vec<&Entity>) = vertices
            .iter()
            .partition(|v| v.int(70).unwrap_or(0) & 0xc0 == 0x80);
        for f in faces {
            let corners: Vec<Point> = (71..=74)
                .filter_map(|c| f.int(c))
                .filter_map(|n| points.get((n.unsigned_abs() as usize).checked_sub(1)?))
                .map(|v| point(v))
                .collect();
            if let Some(&first) = corners.first() {
                line(&[&corners[..], &[first]].concat(), false);
            }
        }
        return;
    }
    let points: Vec<(Point, f64)> = vertices
        .iter()
        // A curve's frame is kept beside the curve.
        .filter(|v| v.int(70).unwrap_or(0) & 16 == 0 || flags & 16 != 0)
        .map(|v| (point(v), v.num(42).unwrap_or(0.0)))
        .collect();
    if flags & 16 != 0 {
        let columns = e.int(72).unwrap_or(0).max(1) as usize;
        let net: Vec<Point> = points.iter().map(|p| p.0).collect();
        for row in net.chunks(columns) {
            line(row, false);
        }
        for column in 0..columns.min(net.len()) {
            let down: Vec<Point> = net.iter().skip(column).step_by(columns).copied().collect();
            line(&down, false);
        }
        return;
    }
    line(&bulged(&points, flags & 1 != 0), flags & 8 == 0);
}

fn spline(e: &Entity) -> Vec<Point> {
    let control = e.points(10);
    let all = |code| -> Vec<f64> {
        let of = e.pairs.iter().filter(|p| p.0 == code);
        of.filter_map(|p| super::entity::number(p.1)).collect()
    };
    curve(
        &control,
        &all(40),
        &all(41),
        e.int(71).unwrap_or(3).clamp(1, 11) as usize,
    )
    // Without its frame, straight through the points it was fitted to.
    .unwrap_or_else(|| {
        let fitted = e.points(11);
        if fitted.is_empty() { control } else { fitted }
    })
}

/// A curve by its frame, its knots and its weights, by de Boor's steps.
pub(super) fn curve(
    frame: &[Point],
    knots: &[f64],
    weights: &[f64],
    degree: usize,
) -> Option<Vec<Point>> {
    if frame.len() <= degree || knots.len() < frame.len() + degree + 1 {
        return None;
    }
    let pieces = (frame.len() - degree) * 10;
    let (from, to) = (knots[degree], knots[frame.len()]);
    let mut out = Vec::with_capacity(pieces + 1);
    let mut span = degree;
    for i in 0..=pieces {
        let t = from + (to - from) * i as f64 / pieces as f64;
        while span + 1 < frame.len() && t >= knots[span + 1] {
            span += 1;
        }
        let mut d: Vec<[f64; 3]> = (0..=degree)
            .map(|j| {
                let n = span - degree + j;
                let w = weights.get(n).copied().unwrap_or(1.0);
                [frame[n].0 * w, frame[n].1 * w, w]
            })
            .collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let left = knots[span - degree + j];
                let wide = knots[span + 1 + j - r] - left;
                let a = if wide > 0.0 { (t - left) / wide } else { 0.0 };
                d[j] = std::array::from_fn(|k| d[j - 1][k] * (1.0 - a) + d[j][k] * a);
            }
        }
        let [x, y, w] = d[degree];
        if w != 0.0 {
            out.push((x / w, y / w));
        }
    }
    Some(out)
}
