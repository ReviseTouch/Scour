//! STL, what every 3D printer reads: triangles and nothing else, each
//! written with its own three corners — in binary, a count and fifty bytes
//! a triangle, or in text, `facet` after `facet`.

use crate::{MOST_TRIANGLES, Model, Up, Welder};

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    let binary = b.len() >= 84 && {
        let n = u64::from(u32::from_le_bytes([b[80], b[81], b[82], b[83]]));
        84 + n * 50 == b.len() as u64 || !looks_text(b)
    };
    if binary { binary_stl(b) } else { text_stl(b) }
}

/// Text: `solid`, and a `facet` soon after. A binary file's header often
/// starts with `solid` too, and never holds a facet.
fn looks_text(b: &[u8]) -> bool {
    let head = &b[..b.len().min(1024)];
    let start = head
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(0);
    head[start..].starts_with(b"solid") && (memfind(head, b"facet") || memfind(head, b"endsolid"))
}

fn memfind(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn binary_stl(b: &[u8]) -> Result<Model, String> {
    let said = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
    let there = (b.len() - 84) / 50;
    let n = said.min(there);
    if n == 0 {
        return Err("an STL with no triangles".into());
    }
    let mut m = Model::new("binary STL", Up::Z);
    let header: String = String::from_utf8_lossy(&b[..80])
        .split('\0')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let header = header.trim();
    let header = header.strip_prefix("solid").map_or(header, str::trim);
    if !header.is_empty() {
        m.facts.push(("Header", header.to_owned()));
    }
    if said > there {
        m.facts.push((
            "Triangles said",
            format!(
                "{}, {} in the file",
                crate::grouped(said),
                crate::grouped(there)
            ),
        ));
    }
    let mut weld = Welder::default();
    let take = n.min(MOST_TRIANGLES);
    m.cut = take < n;
    m.triangles.reserve(take);
    let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    'triangles: for k in 0..take {
        let at = 84 + k * 50 + 12;
        let mut t = [0u32; 3];
        for (c, slot) in t.iter_mut().enumerate() {
            let p = at + c * 12;
            let Some(i) = weld.add([f(p), f(p + 4), f(p + 8)]) else {
                m.cut = true;
                break 'triangles;
            };
            *slot = i;
        }
        m.triangles.push(t);
    }
    m.vertices = weld.vertices;
    Ok(m)
}

fn text_stl(b: &[u8]) -> Result<Model, String> {
    let mut m = Model::new("text STL", Up::Z);
    let first = b.split(|&c| c == b'\n').next().unwrap_or_default();
    let name = String::from_utf8_lossy(first);
    let name = name
        .trim()
        .strip_prefix("solid")
        .map(str::trim)
        .unwrap_or("");
    if !name.is_empty() {
        m.name = Some(name.to_owned());
    }
    let mut weld = Welder::default();
    let mut corners: Vec<u32> = Vec::with_capacity(3);
    let mut solids = 0usize;
    let mut words = b
        .split(|c| c.is_ascii_whitespace())
        .filter(|w| !w.is_empty());
    while let Some(w) = words.next() {
        match w {
            b"solid" => solids += 1,
            b"vertex" => {
                let mut p = [0f32; 3];
                for v in &mut p {
                    *v = words
                        .next()
                        .and_then(crate::number)
                        .ok_or("a vertex without three numbers")?;
                }
                let Some(i) = weld.add(p) else {
                    m.cut = true;
                    break;
                };
                corners.push(i);
                if corners.len() == 3 {
                    m.triangles.push([corners[0], corners[1], corners[2]]);
                    corners.clear();
                    if m.triangles.len() >= MOST_TRIANGLES {
                        m.cut = true;
                        break;
                    }
                }
            }
            b"endloop" => corners.clear(),
            _ => {}
        }
    }
    if m.triangles.is_empty() {
        return Err("an STL with no facets".into());
    }
    if solids > 1 {
        m.facts.push(("Solids", solids.to_string()));
    }
    m.vertices = weld.vertices;
    Ok(m)
}
