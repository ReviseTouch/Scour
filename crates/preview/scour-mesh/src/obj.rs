//! Wavefront OBJ: a text of `v` corners and `f` faces, read a line at a
//! time. Its materials are in an `.mtl` file beside it, named and not read.
//! `.obj` is also what a Windows compiler writes, which is no text: a file
//! with no corner is not taken for a model.

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    let mut m = Model::new("Wavefront OBJ", Up::Y);
    // Corners MeshLab writes with their colour after them.
    let mut corner_colours: Vec<[u8; 3]> = Vec::new();
    let (mut normals, mut uvs, mut objects, mut groups) = (0usize, 0usize, 0usize, 0usize);
    let mut materials: Vec<String> = Vec::new();
    let mut library: Option<String> = None;
    let mut face: Vec<u32> = Vec::with_capacity(8);
    for line in b.split(|&c| c == b'\n') {
        let line = line.trim_ascii();
        let Some(space) = line.iter().position(u8::is_ascii_whitespace) else {
            continue;
        };
        let (key, rest) = (&line[..space], line[space..].trim_ascii());
        let mut words = rest
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        match key {
            b"v" => {
                if m.vertices.len() >= MOST_VERTICES {
                    m.cut = true;
                    continue;
                }
                let mut v = [0f32; 6];
                let mut n = 0;
                for w in words.by_ref().take(6) {
                    v[n] = crate::number(w).ok_or("a corner that is not numbers")?;
                    n += 1;
                }
                if n < 3 {
                    return Err("a corner without three numbers".into());
                }
                m.vertices.push([v[0], v[1], v[2]]);
                if n == 6 {
                    corner_colours.resize(m.vertices.len() - 1, [0; 3]);
                    corner_colours.push([3, 4, 5].map(|k| crate::channel(f64::from(v[k]), false)));
                }
            }
            b"vn" => normals += 1,
            b"vt" => uvs += 1,
            b"f" => {
                if m.triangles.len() >= MOST_TRIANGLES {
                    m.cut = true;
                    continue;
                }
                face.clear();
                for w in words {
                    let index = w.split(|&c| c == b'/').next().unwrap_or_default();
                    let i: i64 = std::str::from_utf8(index)
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .ok_or("a face whose corner is not a number")?;
                    // From 1, or back from the last corner written.
                    let at = if i > 0 {
                        i - 1
                    } else {
                        m.vertices.len() as i64 + i
                    };
                    face.push(u32::try_from(at).unwrap_or(u32::MAX));
                }
                crate::fan(&face, &mut m.triangles);
            }
            b"o" => objects += 1,
            b"g" => groups += 1,
            b"usemtl" => {
                let name = String::from_utf8_lossy(rest).into_owned();
                if !materials.contains(&name) && materials.len() < 1000 {
                    materials.push(name);
                }
            }
            b"mtllib" => library = Some(String::from_utf8_lossy(rest).into_owned()),
            _ => {}
        }
    }
    if m.vertices.is_empty() {
        return Err("no corners: not a Wavefront OBJ".into());
    }
    if !corner_colours.is_empty() {
        corner_colours.resize(m.vertices.len(), [0; 3]);
        m.colours = if m.triangles.is_empty() {
            corner_colours
        } else {
            m.triangles
                .iter()
                .map(|t| corner_colours.get(t[0] as usize).copied().unwrap_or([0; 3]))
                .collect()
        };
    }
    if objects > 0 {
        m.facts.push(("Objects", crate::grouped(objects)));
    }
    if groups > 0 {
        m.facts.push(("Groups", crate::grouped(groups)));
    }
    if normals > 0 {
        m.facts.push(("Normals", crate::grouped(normals)));
    }
    if uvs > 0 {
        m.facts.push(("Texture coordinates", crate::grouped(uvs)));
    }
    if !materials.is_empty() {
        let mut said = materials
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if materials.len() > 8 {
            said.push_str(&format!(" and {} more", materials.len() - 8));
        }
        m.facts.push(("Materials", said));
    }
    if let Some(l) = library {
        m.facts.push(("Material library", l));
    }
    Ok(m)
}
