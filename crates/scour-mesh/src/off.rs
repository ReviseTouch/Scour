//! OFF, the Object File Format of geometry courses and shape benchmarks:
//! `OFF`, how many corners and faces, the corners, then each face as its
//! count and its corners, a colour after it if the file has one; `COFF`'s
//! corners carry theirs, after their normal if `N` says there is one. `.off` is
//! also a file switched off (`nginx.conf.off`): what does not start with
//! the word is not taken for a model.

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    let text = String::from_utf8_lossy(b);
    let mut lines = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty());
    let head = lines.next().ok_or("an empty file")?;
    let mut words = head.split_whitespace();
    let mark = words.next().unwrap_or("");
    // OFF, with what each corner carries before it: ST, C, N, 4, n.
    if !mark.ends_with("OFF") || mark.contains('4') || mark.contains('n') {
        return Err("not an OFF model".into());
    }
    if words.clone().next() == Some("BINARY") {
        return Err("a binary OFF".into());
    }
    let mut counts: Vec<usize> = words.filter_map(|w| w.parse().ok()).collect();
    if counts.len() < 2 {
        counts = lines
            .next()
            .ok_or("an OFF without its counts")?
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect();
    }
    let (nv, nf) = match counts.as_slice() {
        [v, f, ..] => (*v, *f),
        _ => return Err("an OFF without its counts".into()),
    };
    let mut m = Model::new("OFF", Up::Y);
    let prefix = &mark[..mark.len() - 3];
    let colour_at = prefix
        .contains('C')
        .then_some(if prefix.contains('N') { 6 } else { 3 });
    let mut corner_colours = Vec::new();
    for line in lines.by_ref().take(nv.min(MOST_VERTICES)) {
        let mut p = [0f32; 3];
        let mut n = 0;
        for w in line.split_whitespace().take(3) {
            p[n] = w.parse().map_err(|_| "a corner that is not numbers")?;
            n += 1;
        }
        if n < 3 {
            return Err("a corner without three numbers".into());
        }
        m.vertices.push(p);
        if let Some(at) = colour_at {
            let c: Vec<f64> = line
                .split_whitespace()
                .skip(at)
                .take(3)
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [r, g, b] = c[..] {
                let bytes = r > 1.0 || g > 1.0 || b > 1.0;
                corner_colours.push([r, g, b].map(|v| crate::channel(v, bytes)));
            }
        }
    }
    if m.vertices.len() < nv.min(MOST_VERTICES) {
        return Err("an OFF with fewer corners than it says".into());
    }
    m.cut = nv > MOST_VERTICES;
    // Corners past the bound are still lines to pass.
    for _ in MOST_VERTICES..nv {
        if lines.next().is_none() {
            break;
        }
    }
    let mut face = Vec::with_capacity(8);
    for line in lines.take(nf) {
        if m.triangles.len() >= MOST_TRIANGLES {
            m.cut = true;
            break;
        }
        let mut words = line.split_whitespace();
        let Some(n) = words.next().and_then(|w| w.parse::<usize>().ok()) else {
            continue;
        };
        face.clear();
        for w in words.by_ref().take(n) {
            face.push(w.parse::<u32>().unwrap_or(u32::MAX));
        }
        let before = m.triangles.len();
        crate::fan(&face, &mut m.triangles);
        let rest: Vec<f64> = words.filter_map(|w| w.parse().ok()).collect();
        if rest.len() >= 3 {
            let bytes = rest.iter().take(3).any(|&v| v > 1.0);
            let c = [0, 1, 2].map(|k| crate::channel(rest[k], bytes));
            m.colours.resize(before, crate::CLAY);
            m.colours.resize(m.triangles.len(), c);
        }
    }
    if !m.colours.is_empty() {
        m.colours.resize(m.triangles.len(), crate::CLAY);
    } else if corner_colours.len() == m.vertices.len() {
        m.colours = if m.triangles.is_empty() {
            corner_colours
        } else {
            let of = |i: u32| {
                corner_colours
                    .get(i as usize)
                    .copied()
                    .unwrap_or(crate::CLAY)
            };
            m.triangles.iter().map(|t| of(t[0])).collect()
        };
    }
    if mark != "OFF" {
        m.facts.push(("Variant", mark.to_owned()));
    }
    Ok(m)
}
