//! 3D Studio's `.3ds`: chunks, each an id and a length, nested — the
//! editor's objects, each a name and a triangle mesh: its corners, then its
//! faces as three corners and a flag. Nintendo's 3DS games share the
//! extension and not the first chunk.

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

const MAIN: u16 = 0x4D4D;
const EDITOR: u16 = 0x3D3D;
const OBJECT: u16 = 0x4000;
const MESH: u16 = 0x4100;
const CORNERS: u16 = 0x4110;
const FACES: u16 = 0x4120;

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    if b.len() < 6 || u16::from_le_bytes([b[0], b[1]]) != MAIN {
        return Err("not a 3D Studio file".into());
    }
    let mut m = Model::new("3D Studio", Up::Z);
    let mut names = Vec::new();
    let mut base = 0u32;
    walk(b, 0, b.len(), 0, &mut m, &mut names, &mut base);
    if m.triangles.is_empty() {
        return Err("a 3D Studio file with no mesh".into());
    }
    if !names.is_empty() {
        let mut said = names.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        if names.len() > 8 {
            said.push_str(&format!(" and {} more", names.len() - 8));
        }
        m.facts.push(("Objects", said));
    }
    Ok(m)
}

fn walk(
    b: &[u8],
    start: usize,
    end: usize,
    depth: usize,
    m: &mut Model,
    names: &mut Vec<String>,
    base: &mut u32,
) {
    if depth > 16 {
        return;
    }
    let u16_at = |at: usize| b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
    let mut at = start;
    while at + 6 <= end {
        let id = u16::from_le_bytes([b[at], b[at + 1]]);
        let len = u32::from_le_bytes([b[at + 2], b[at + 3], b[at + 4], b[at + 5]]) as usize;
        if len < 6 || at.saturating_add(len) > end {
            break;
        }
        let (body, stop) = (at + 6, at + len);
        match id {
            MAIN | EDITOR | MESH => walk(b, body, stop, depth + 1, m, names, base),
            OBJECT => {
                let name_end = b[body..stop]
                    .iter()
                    .position(|&c| c == 0)
                    .map_or(stop, |n| body + n);
                if names.len() < 10_000 {
                    names.push(
                        String::from_utf8_lossy(&b[body..name_end.min(body + 64)]).into_owned(),
                    );
                }
                walk(b, (name_end + 1).min(stop), stop, depth + 1, m, names, base);
            }
            CORNERS => {
                let n = usize::from(u16_at(body).unwrap_or(0));
                *base = m.vertices.len() as u32;
                for k in 0..n {
                    if m.vertices.len() >= MOST_VERTICES {
                        m.cut = true;
                        break;
                    }
                    let p = body + 2 + k * 12;
                    let Some(v) = b.get(p..p + 12) else { break };
                    let f = |o: usize| f32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
                    m.vertices.push([f(0), f(4), f(8)]);
                }
            }
            FACES => {
                let n = usize::from(u16_at(body).unwrap_or(0));
                for k in 0..n {
                    if m.triangles.len() >= MOST_TRIANGLES {
                        m.cut = true;
                        break;
                    }
                    let p = body + 2 + k * 8;
                    let (Some(a), Some(c), Some(d)) = (u16_at(p), u16_at(p + 2), u16_at(p + 4))
                    else {
                        break;
                    };
                    m.triangles
                        .push([a, c, d].map(|i| base.saturating_add(u32::from(i))));
                }
            }
            _ => {}
        }
        at = stop;
    }
}
