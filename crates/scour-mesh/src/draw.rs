//! A model drawn as a picture: seen from in front, a little to the right
//! and from above, as if it stood on a table; lit from above on the left;
//! each triangle flat, and its outline inked where it stands against the
//! paper or in front of what is behind it. Drawn at twice the size and
//! averaged down, so its edges are smooth.

use crate::{CLAY, Model, Up};

/// Pixels drawn for each pixel shown, across and down.
const SS: usize = 2;
const PAPER: [u8; 3] = [255, 255, 255];
const INK: [f32; 3] = [62.0, 68.0, 78.0];
/// Room left around the model, a share of the picture's side.
const MARGIN: f32 = 0.06;

/// Rows of RGB, top first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn scaled(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn add3(a: V3, b: V3, c: V3) -> V3 {
    [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]]
}
fn unit(a: V3) -> Option<V3> {
    let n = dot(a, a).sqrt();
    (n > 0.0 && n.is_finite()).then(|| scaled(a, 1.0 / n))
}

/// The model, `width` pixels across, as tall as its shape asks — from half
/// as tall as wide to square. None for a model with nothing to draw.
pub fn draw(model: &Model, width: u32) -> Option<Picture> {
    let width = width.clamp(64, 2048);
    // Z up inside: Y-up files turned so their front, +Z, faces the viewer.
    let upright = |p: &V3| -> V3 {
        match model.up {
            Up::Z => *p,
            Up::Y => [p[0], -p[2], p[1]],
        }
    };
    let (az, el) = (30f32.to_radians(), 24f32.to_radians());
    let forward: V3 = [-az.sin() * el.cos(), az.cos() * el.cos(), -el.sin()];
    let right = unit([forward[1], -forward[0], 0.0])?;
    let up = cross(right, forward);
    let seen: Vec<V3> = model
        .vertices
        .iter()
        .map(|p| {
            let q = upright(p);
            [dot(q, right), dot(q, up), dot(q, forward)]
        })
        .collect();
    let used: Box<dyn Iterator<Item = usize>> = if model.is_cloud() {
        Box::new(0..seen.len())
    } else {
        Box::new(model.triangles.iter().flatten().map(|&i| i as usize))
    };
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for i in used {
        for k in 0..3 {
            lo[k] = lo[k].min(seen[i][k]);
            hi[k] = hi[k].max(seen[i][k]);
        }
    }
    if lo[0] > hi[0] {
        return None;
    }
    let span = [
        (hi[0] - lo[0]).max(1e-9),
        (hi[1] - lo[1]).max(1e-9),
        (hi[2] - lo[2]).max(1e-9),
    ];
    let w_out = width as f32;
    let h_out = (w_out * span[1] / span[0])
        .clamp(w_out * 0.5, w_out)
        .round();
    let height = h_out as u32;
    let scale = ((w_out * (1.0 - 2.0 * MARGIN)) / span[0])
        .min((h_out * (1.0 - 2.0 * MARGIN)) / span[1])
        * SS as f32;
    let (w, h) = (width as usize * SS, height as usize * SS);
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let screen = |s: &V3| -> V3 {
        [
            (s[0] - centre[0]) * scale + w as f32 / 2.0,
            h as f32 / 2.0 - (s[1] - centre[1]) * scale,
            s[2],
        ]
    };
    let pts: Vec<V3> = seen.iter().map(screen).collect();
    let mut depth = vec![f32::INFINITY; w * h];
    let mut colour = vec![PAPER; w * h];

    if model.is_cloud() {
        splat(model, &pts, lo[2], span[2], w, h, &mut depth, &mut colour);
    } else {
        // Toward the light: above, to the left, and from the viewer's side;
        // and a weaker one from the right.
        let key = unit(add3(
            scaled(up, 0.8),
            scaled(right, -0.45),
            scaled(forward, -0.55),
        ))?;
        let fill = unit(add3(
            scaled(right, 0.7),
            scaled(forward, -0.3),
            scaled(up, -0.2),
        ))?;
        let coloured = model.colours.len() == model.triangles.len();
        for (k, t) in model.triangles.iter().enumerate() {
            let [a, b, c] = t.map(|i| upright(&model.vertices[i as usize]));
            let mut n = unit(cross(sub(b, a), sub(c, a))).unwrap_or(scaled(forward, -1.0));
            // Either side faces the viewer: many files do not keep their
            // triangles' winding.
            if dot(n, forward) > 0.0 {
                n = scaled(n, -1.0);
            }
            let light = 0.24
                + 0.58 * dot(n, key).max(0.0)
                + 0.16 * dot(n, fill).max(0.0)
                + 0.14 * (-dot(n, forward)).max(0.0);
            let base = if coloured { model.colours[k] } else { CLAY };
            let shade = base.map(|c| (f32::from(c) * light.min(1.12)).min(255.0) as u8);
            let [p0, p1, p2] = t.map(|i| pts[i as usize]);
            triangle(p0, p1, p2, shade, w, h, &mut depth, &mut colour);
        }
        outline(span[2], w, h, &depth, &mut colour);
    }

    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let mut sum = [0u32; 3];
            for dy in 0..SS {
                for dx in 0..SS {
                    let c = colour[(y * SS + dy) * w + x * SS + dx];
                    for k in 0..3 {
                        sum[k] += u32::from(c[k]);
                    }
                }
            }
            rgb.extend(sum.map(|s| (s / (SS * SS) as u32) as u8));
        }
    }
    Some(Picture { width, height, rgb })
}

/// One triangle into the depth buffer, nearest kept.
fn triangle(
    p0: V3,
    p1: V3,
    p2: V3,
    shade: [u8; 3],
    w: usize,
    h: usize,
    depth: &mut [f32],
    colour: &mut [[u8; 3]],
) {
    let edge =
        |a: V3, b: V3, x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let area = edge(p0, p1, p2[0], p2[1]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let x0 = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as usize;
    let x1 = (p0[0].max(p1[0]).max(p2[0]).ceil() as isize).min(w as isize - 1);
    let y0 = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as usize;
    let y1 = (p0[1].max(p1[1]).max(p2[1]).ceil() as isize).min(h as isize - 1);
    if x1 < 0 || y1 < 0 {
        return;
    }
    let inv = 1.0 / area;
    for y in y0..=y1 as usize {
        let py = y as f32 + 0.5;
        for x in x0..=x1 as usize {
            let px = x as f32 + 0.5;
            let b0 = edge(p1, p2, px, py) * inv;
            let b1 = edge(p2, p0, px, py) * inv;
            let b2 = edge(p0, p1, px, py) * inv;
            if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                continue;
            }
            let d = b0 * p0[2] + b1 * p1[2] + b2 * p2[2];
            let at = y * w + x;
            if d < depth[at] {
                depth[at] = d;
                colour[at] = shade;
            }
        }
    }
}

/// A cloud of points, each a small square, nearer ones brighter.
fn splat(
    model: &Model,
    pts: &[V3],
    near: f32,
    deep: f32,
    w: usize,
    h: usize,
    depth: &mut [f32],
    colour: &mut [[u8; 3]],
) {
    let r: isize = match pts.len() {
        0..5_000 => 3,
        5_000..60_000 => 2,
        _ => 1,
    } * SS as isize
        / 2;
    let coloured = model.colours.len() == pts.len();
    for (i, p) in pts.iter().enumerate() {
        let t = (p[2] - near) / deep;
        let base = if coloured { model.colours[i] } else { CLAY };
        let shade = base.map(|c| (f32::from(c) * (1.08 - 0.4 * t)).clamp(0.0, 255.0) as u8);
        let (cx, cy) = (p[0] as isize, p[1] as isize);
        for y in (cy - r).max(0)..=(cy + r).min(h as isize - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(w as isize - 1) {
                let at = y as usize * w + x as usize;
                if p[2] < depth[at] {
                    depth[at] = p[2];
                    colour[at] = shade;
                }
            }
        }
    }
}

/// Ink where the model meets the paper, and lighter ink where a near part
/// stands in front of a far one.
fn outline(deep: f32, w: usize, h: usize, depth: &[f32], colour: &mut [[u8; 3]]) {
    let step = deep * 0.04;
    let mut ink = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let at = y * w + x;
            let d = depth[at];
            if !d.is_finite() {
                continue;
            }
            let mut amount = 0f32;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx >= w || ny >= h {
                    amount = amount.max(0.85);
                    continue;
                }
                let e = depth[ny * w + nx];
                if !e.is_finite() {
                    amount = amount.max(0.85);
                } else if d - e > step {
                    amount = amount.max(0.55);
                }
            }
            ink[at] = amount;
        }
    }
    for (c, &k) in colour.iter_mut().zip(&ink) {
        if k > 0.0 {
            *c = [0, 1, 2].map(|i| (f32::from(c[i]) * (1.0 - k) + INK[i] * k) as u8);
        }
    }
}
