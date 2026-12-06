//! PLY, the Stanford format scanners write: a text header naming its
//! elements and their properties, then the elements in text or in binary
//! of either byte order. Often a cloud of points and no faces at all.

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ty {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Ty {
    fn of(name: &str) -> Option<Ty> {
        Some(match name {
            "char" | "int8" => Ty::I8,
            "uchar" | "uint8" => Ty::U8,
            "short" | "int16" => Ty::I16,
            "ushort" | "uint16" => Ty::U16,
            "int" | "int32" => Ty::I32,
            "uint" | "uint32" => Ty::U32,
            "float" | "float32" => Ty::F32,
            "double" | "float64" => Ty::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Ty::I8 | Ty::U8 => 1,
            Ty::I16 | Ty::U16 => 2,
            Ty::I32 | Ty::U32 | Ty::F32 => 4,
            Ty::F64 => 8,
        }
    }
}

#[derive(Debug)]
struct Property {
    name: String,
    ty: Ty,
    /// A list's count's type.
    list: Option<Ty>,
}

#[derive(Debug)]
struct Element {
    name: String,
    count: usize,
    properties: Vec<Property>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Layout {
    Text,
    Little,
    Big,
}

/// The body, read a value at a time in whichever layout it has.
struct Body<'a> {
    b: &'a [u8],
    at: usize,
    layout: Layout,
}

impl Body<'_> {
    fn value(&mut self, ty: Ty) -> Option<f64> {
        if self.layout == Layout::Text {
            let b = self.b;
            while self.at < b.len() && b[self.at].is_ascii_whitespace() {
                self.at += 1;
            }
            let start = self.at;
            while self.at < b.len() && !b[self.at].is_ascii_whitespace() {
                self.at += 1;
            }
            return std::str::from_utf8(&b[start..self.at]).ok()?.parse().ok();
        }
        let n = ty.size();
        let raw = self.b.get(self.at..self.at + n)?;
        self.at += n;
        let mut w = [0u8; 8];
        w[..n].copy_from_slice(raw);
        if self.layout == Layout::Big {
            w[..n].reverse();
        }
        Some(match ty {
            Ty::I8 => f64::from(w[0] as i8),
            Ty::U8 => f64::from(w[0]),
            Ty::I16 => f64::from(i16::from_le_bytes([w[0], w[1]])),
            Ty::U16 => f64::from(u16::from_le_bytes([w[0], w[1]])),
            Ty::I32 => f64::from(i32::from_le_bytes([w[0], w[1], w[2], w[3]])),
            Ty::U32 => f64::from(u32::from_le_bytes([w[0], w[1], w[2], w[3]])),
            Ty::F32 => f64::from(f32::from_le_bytes([w[0], w[1], w[2], w[3]])),
            Ty::F64 => f64::from_le_bytes(w),
        })
    }
}

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    if !b.starts_with(b"ply") {
        return Err("not a PLY file".into());
    }
    let end = find(&b[..b.len().min(1 << 16)], b"end_header").ok_or("a PLY header with no end")?;
    let mut body_at = end + b"end_header".len();
    // The line ends once: `\n`, or `\r\n`.
    if b.get(body_at) == Some(&b'\r') {
        body_at += 1;
    }
    if b.get(body_at) == Some(&b'\n') {
        body_at += 1;
    }
    let header = String::from_utf8_lossy(&b[..end]);
    let mut layout = None;
    let mut elements: Vec<Element> = Vec::new();
    let mut comments = Vec::new();
    for line in header.lines().skip(1) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["format", f, ..] => {
                layout = Some(match *f {
                    "ascii" => Layout::Text,
                    "binary_little_endian" => Layout::Little,
                    "binary_big_endian" => Layout::Big,
                    other => return Err(format!("a PLY in {other}")),
                });
            }
            ["element", name, count] => elements.push(Element {
                name: (*name).to_owned(),
                count: count.parse().map_err(|_| "an element without a count")?,
                properties: Vec::new(),
            }),
            ["property", "list", count, item, name] => {
                let e = elements.last_mut().ok_or("a property before any element")?;
                e.properties.push(Property {
                    name: (*name).to_owned(),
                    ty: Ty::of(item).ok_or("a property of no known type")?,
                    list: Some(Ty::of(count).ok_or("a list of no known count")?),
                });
            }
            ["property", ty, name] => {
                let e = elements.last_mut().ok_or("a property before any element")?;
                e.properties.push(Property {
                    name: (*name).to_owned(),
                    ty: Ty::of(ty).ok_or("a property of no known type")?,
                    list: None,
                });
            }
            ["comment", ..] | ["obj_info", ..] => {
                let said = line.split_once(' ').map_or("", |(_, r)| r.trim());
                if !said.is_empty() && comments.len() < 4 {
                    comments.push(said.to_owned());
                }
            }
            _ => {}
        }
    }
    let layout = layout.ok_or("a PLY that does not say its format")?;
    let mut m = Model::new(
        match layout {
            Layout::Text => "PLY (text)",
            Layout::Little => "PLY (binary)",
            Layout::Big => "PLY (binary, big-endian)",
        },
        Up::Y,
    );
    let mut body = Body {
        b,
        at: body_at,
        layout,
    };
    let mut point_colours: Vec<[u8; 3]> = Vec::new();
    let mut face: Vec<u32> = Vec::with_capacity(8);
    let mut list: Vec<f64> = Vec::with_capacity(8);
    'elements: for e in &elements {
        let is_vertex = e.name == "vertex";
        let is_face = e.name == "face";
        let find = |names: &[&str]| {
            e.properties
                .iter()
                .position(|p| names.contains(&p.name.as_str()))
        };
        let (x, y, z) = (find(&["x"]), find(&["y"]), find(&["z"]));
        let rgb = [
            find(&["red", "r", "diffuse_red"]),
            find(&["green", "g", "diffuse_green"]),
            find(&["blue", "b", "diffuse_blue"]),
        ];
        let coloured = rgb.iter().all(Option::is_some);
        // Colours in bytes, or in floats from 0 to 1.
        let bytes = rgb
            .iter()
            .flatten()
            .any(|&i| !matches!(e.properties[i].ty, Ty::F32 | Ty::F64));
        let colour_of = |values: &[f64]| rgb.map(|i| crate::channel(values[i.unwrap_or(0)], bytes));
        let corners = e.properties.iter().position(|p| {
            p.list.is_some() && matches!(p.name.as_str(), "vertex_indices" | "vertex_index")
        });
        // A count larger than the file could hold is a lie, not a loop.
        let least = if layout == Layout::Text {
            1
        } else {
            e.properties
                .iter()
                .map(|p| p.list.unwrap_or(p.ty).size())
                .sum::<usize>()
                .max(1)
        };
        let count = e.count.min((b.len() - body.at.min(b.len())) / least + 1);
        let mut values = vec![0f64; e.properties.len()];
        for _ in 0..count {
            for (k, p) in e.properties.iter().enumerate() {
                match p.list {
                    None => {
                        let Some(v) = body.value(p.ty) else {
                            break 'elements;
                        };
                        values[k] = v;
                    }
                    Some(count_ty) => {
                        let Some(n) = body.value(count_ty) else {
                            break 'elements;
                        };
                        let n = n.max(0.0) as usize;
                        list.clear();
                        for _ in 0..n.min(1 << 16) {
                            let Some(v) = body.value(p.ty) else {
                                break 'elements;
                            };
                            if Some(k) == corners {
                                list.push(v);
                            }
                        }
                    }
                }
            }
            if is_vertex {
                if m.vertices.len() >= MOST_VERTICES {
                    m.cut = true;
                    continue;
                }
                let at = |i: Option<usize>| i.map_or(0.0, |i| values[i] as f32);
                m.vertices.push([at(x), at(y), at(z)]);
                if coloured {
                    point_colours.push(colour_of(&values));
                }
            } else if is_face {
                if m.triangles.len() >= MOST_TRIANGLES {
                    m.cut = true;
                    continue;
                }
                face.clear();
                face.extend(
                    list.iter()
                        .map(|&v| if v >= 0.0 { v as u32 } else { u32::MAX }),
                );
                let before = m.triangles.len();
                crate::fan(&face, &mut m.triangles);
                if coloured {
                    m.colours.resize(before, [0; 3]);
                    m.colours.resize(m.triangles.len(), colour_of(&values));
                }
            }
        }
    }
    if m.vertices.is_empty() {
        return Err("a PLY with no vertices".into());
    }
    // Colours by face, else by corner: a face takes its first corner's.
    if !m.colours.is_empty() {
        m.colours.resize(m.triangles.len(), [0; 3]);
    } else if !point_colours.is_empty() {
        m.colours = if m.triangles.is_empty() {
            point_colours
        } else {
            m.triangles
                .iter()
                .map(|t| point_colours.get(t[0] as usize).copied().unwrap_or([0; 3]))
                .collect()
        };
    }
    for e in &elements {
        if !matches!(e.name.as_str(), "vertex" | "face") {
            m.facts
                .push(("Element", format!("{} × {}", e.name, e.count)));
        }
    }
    for c in comments {
        m.facts.push(("Comment", c));
    }
    Ok(m)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
