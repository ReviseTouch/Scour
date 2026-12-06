//! What a model measures: the box it fills, its surface, whether it is
//! closed — every edge shared by exactly two triangles, what a printer
//! needs — and, when it is, the volume it holds.

use crate::Model;

/// Checked closed up to this many triangles; past it, not said.
const MOST_CHECKED: usize = 2 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    /// Width, depth and height, in the file's axes.
    pub size: [f64; 3],
    pub area: f64,
    /// None when it was too large to check.
    pub closed: Option<bool>,
    /// What it holds, when it is closed.
    pub volume: Option<f64>,
    /// Corners in distinct places.
    pub corners: usize,
}

impl Model {
    pub fn measure(&self) -> Option<Measure> {
        let (lo, hi) = self.bounds()?;
        let size = [0, 1, 2].map(|k| f64::from(hi[k]) - f64::from(lo[k]));
        if self.is_cloud() {
            return Some(Measure {
                size,
                area: 0.0,
                closed: None,
                volume: None,
                corners: self.vertices.len(),
            });
        }
        let v = |i: u32| self.vertices[i as usize].map(f64::from);
        let (mut area, mut signed) = (0.0f64, 0.0f64);
        for t in &self.triangles {
            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = cross(ab, ac);
            area += 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            signed += dot(a, cross(b, c)) / 6.0;
        }
        let (closed, corners) = if self.triangles.len() <= MOST_CHECKED {
            let (same, corners) = same_places(&self.vertices);
            (Some(closed(&self.triangles, &same)), corners)
        } else {
            (None, self.vertices.len())
        };
        Some(Measure {
            size,
            area,
            closed,
            volume: (closed == Some(true)).then_some(signed.abs()),
            corners,
        })
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Each corner's first twin in place: a mesh split at its seams (a glTF's,
/// for its normals) is closed if its places are.
fn same_places(vertices: &[[f32; 3]]) -> (Vec<u32>, usize) {
    let key = |p: &[f32; 3]| p.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
    let mut order: Vec<u32> = (0..vertices.len() as u32).collect();
    order.sort_unstable_by_key(|&i| key(&vertices[i as usize]));
    let mut same = vec![0u32; vertices.len()];
    let mut places = 0;
    let mut k = 0;
    while k < order.len() {
        let first = order[k];
        let here = key(&vertices[first as usize]);
        places += 1;
        while k < order.len() && key(&vertices[order[k] as usize]) == here {
            same[order[k] as usize] = first;
            k += 1;
        }
    }
    (same, places)
}

fn closed(triangles: &[[u32; 3]], same: &[u32]) -> bool {
    let mut edges: Vec<u64> = Vec::with_capacity(triangles.len() * 3);
    for t in triangles {
        let t = t.map(|i| same[i as usize]);
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            continue;
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edges.push((u64::from(a.min(b)) << 32) | u64::from(a.max(b)));
        }
    }
    if edges.is_empty() {
        return false;
    }
    edges.sort_unstable();
    edges.chunk_by(|a, b| a == b).all(|run| run.len() == 2)
}
