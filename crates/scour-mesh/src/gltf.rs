//! glTF 2.0, the Khronos Group's format for what a screen shows: JSON
//! naming buffers, views into them and accessors over those, meshes made of
//! them, and nodes placing meshes in a scene. `.glb` carries the JSON and
//! its one buffer in a file; a `.gltf`'s buffers are in it as `data:` URIs
//! or in files beside it, which are named and not read.

use serde_json::Value;

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

const JSON: u32 = 0x4E4F_534A;
const BIN: u32 = 0x004E_4942;

/// Column after column, as glTF writes a matrix.
type Matrix = [f32; 16];
const IDENTITY: Matrix = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    let mut c = [0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            c[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    c
}

fn apply(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
}

/// A node's own placement: its matrix, or its move, turn and scale.
fn local(node: &Value) -> Matrix {
    let floats = |v: &Value| -> Option<Vec<f32>> {
        v.as_array()?
            .iter()
            .map(|x| x.as_f64().map(|f| f as f32))
            .collect()
    };
    if let Some(m) = floats(&node["matrix"]).and_then(|v| <Matrix>::try_from(v).ok()) {
        return m;
    }
    let t = floats(&node["translation"])
        .filter(|v| v.len() == 3)
        .unwrap_or(vec![0.; 3]);
    let q = floats(&node["rotation"])
        .filter(|v| v.len() == 4)
        .unwrap_or(vec![0., 0., 0., 1.]);
    let s = floats(&node["scale"])
        .filter(|v| v.len() == 3)
        .unwrap_or(vec![1.; 3]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        (1. - 2. * (y * y + z * z)) * s[0],
        2. * (x * y + w * z) * s[0],
        2. * (x * z - w * y) * s[0],
        0.,
        2. * (x * y - w * z) * s[1],
        (1. - 2. * (x * x + z * z)) * s[1],
        2. * (y * z + w * x) * s[1],
        0.,
        2. * (x * z + w * y) * s[2],
        2. * (y * z - w * x) * s[2],
        (1. - 2. * (x * x + y * y)) * s[2],
        0.,
        t[0],
        t[1],
        t[2],
        1.,
    ]
}

/// The JSON chunk and the buffer chunk of a `.glb`.
fn chunks(b: &[u8]) -> Result<(&[u8], Option<&[u8]>), String> {
    let u = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    match u(4) {
        Some(2) => {}
        Some(v) => return Err(format!("a binary glTF {v}")),
        None => return Err("a cut binary glTF".into()),
    }
    let end = (u(8).unwrap_or(0) as usize).min(b.len());
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while at + 8 <= end {
        let (Some(n), Some(kind)) = (u(at), u(at + 4)) else {
            break;
        };
        let n = n as usize;
        let Some(data) = b.get(at + 8..(at + 8).saturating_add(n)) else {
            break;
        };
        if kind == JSON && json.is_none() {
            json = Some(data);
        } else if kind == BIN && bin.is_none() {
            bin = Some(data);
        }
        at += 8 + n;
    }
    Ok((json.ok_or("a binary glTF with no JSON")?, bin))
}

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    let binary = b.starts_with(b"glTF");
    let (json, bin) = if binary { chunks(b)? } else { (b, None) };
    let doc: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let version = doc["asset"]["version"].as_str().unwrap_or("?");
    if !version.starts_with('2') {
        return Err(format!("glTF {version}"));
    }
    let mut m = Model::new(
        &format!("glTF {version}{}", if binary { " (binary)" } else { "" }),
        Up::Y,
    );
    m.unit = Some("m");
    for (label, key) in [("Generator", "generator"), ("Copyright", "copyright")] {
        if let Some(v) = doc["asset"][key].as_str().filter(|v| !v.is_empty()) {
            m.facts.push((label, v.chars().take(300).collect()));
        }
    }
    let buffers: Vec<Option<Vec<u8>>> = doc["buffers"]
        .as_array()
        .map(|all| {
            all.iter()
                .enumerate()
                .map(|(i, buffer)| match buffer["uri"].as_str() {
                    Some(uri) if uri.starts_with("data:") => uri
                        .split_once(',')
                        .and_then(|(_, data)| crate::base64(data)),
                    Some(uri) => {
                        m.unread.push(format!("{uri}, the buffer beside it"));
                        None
                    }
                    None if i == 0 => bin.map(<[u8]>::to_vec),
                    None => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let mut g = Gather {
        doc: &doc,
        buffers: &buffers,
        model: m,
        colours: Vec::new(),
        coloured: false,
        visits: 0,
        compressed: 0,
    };
    let scene = &doc["scenes"][doc["scene"].as_u64().unwrap_or(0) as usize];
    if let Some(roots) = scene["nodes"].as_array() {
        for r in roots {
            if let Some(i) = r.as_u64() {
                g.node(i as usize, &IDENTITY, 0);
            }
        }
    } else if let Some(meshes) = doc["meshes"].as_array() {
        for i in 0..meshes.len() {
            g.mesh(i, &IDENTITY);
        }
    }
    let Gather {
        mut model,
        colours,
        coloured,
        compressed,
        ..
    } = g;
    if coloured {
        model.colours = colours;
    }
    if compressed > 0 {
        model.unread.push(format!(
            "{compressed} primitives compressed (Draco or meshopt)"
        ));
    }
    let count = |key: &str| doc[key].as_array().map_or(0, Vec::len);
    for (label, key) in [
        ("Meshes", "meshes"),
        ("Nodes", "nodes"),
        ("Materials", "materials"),
        ("Textures", "textures"),
        ("Animations", "animations"),
        ("Skins", "skins"),
    ] {
        if count(key) > 0 {
            model.facts.push((label, crate::grouped(count(key))));
        }
    }
    if let Some(used) = doc["extensionsUsed"].as_array().filter(|u| !u.is_empty()) {
        let names: Vec<&str> = used.iter().filter_map(Value::as_str).take(12).collect();
        model.facts.push(("Extensions", names.join(", ")));
    }
    if model.vertices.is_empty() && model.unread.is_empty() {
        return Err("a glTF with no mesh".into());
    }
    Ok(model)
}

struct Gather<'a> {
    doc: &'a Value,
    buffers: &'a [Option<Vec<u8>>],
    model: Model,
    /// One a triangle, kept whether or not any has a colour of its own.
    colours: Vec<[u8; 3]>,
    coloured: bool,
    visits: usize,
    compressed: usize,
}

impl Gather<'_> {
    fn node(&mut self, i: usize, parent: &Matrix, depth: usize) {
        self.visits += 1;
        if depth > 64 || self.visits > 100_000 || self.model.cut {
            return;
        }
        let node = &self.doc["nodes"][i];
        if node.is_null() {
            return;
        }
        let world = times(parent, &local(node));
        if let Some(mesh) = node["mesh"].as_u64() {
            self.mesh(mesh as usize, &world);
        }
        if let Some(children) = node["children"].as_array() {
            for c in children {
                if let Some(c) = c.as_u64() {
                    self.node(c as usize, &world, depth + 1);
                }
            }
        }
    }

    fn mesh(&mut self, i: usize, world: &Matrix) {
        let Some(primitives) = self.doc["meshes"][i]["primitives"].as_array() else {
            return;
        };
        for p in primitives {
            if self.model.cut {
                return;
            }
            if !p["extensions"]["KHR_draco_mesh_compression"].is_null() {
                self.compressed += 1;
                continue;
            }
            let Some(at) = p["attributes"]["POSITION"].as_u64() else {
                continue;
            };
            let Ok(Some(corners)) = self.positions(at as usize) else {
                continue;
            };
            let mode = p["mode"].as_u64().unwrap_or(4);
            let order: Vec<u32> = match p["indices"].as_u64() {
                Some(a) => match self.indices(a as usize) {
                    Ok(Some(v)) => v,
                    _ => continue,
                },
                None => (0..corners.len() as u32).collect(),
            };
            if self.model.vertices.len() + corners.len() > MOST_VERTICES {
                self.model.cut = true;
                return;
            }
            let start = self.model.vertices.len() as u32;
            self.model
                .vertices
                .extend(corners.iter().map(|&c| apply(world, c)));
            let tri = |k: [u32; 3]| k.map(|v| start.saturating_add(v));
            match mode {
                4 => self
                    .model
                    .triangles
                    .extend(order.as_chunks::<3>().0.iter().map(|c| tri(*c))),
                5 => self
                    .model
                    .triangles
                    .extend(order.windows(3).enumerate().map(|(k, w)| {
                        if k % 2 == 0 {
                            tri([w[0], w[1], w[2]])
                        } else {
                            tri([w[1], w[0], w[2]])
                        }
                    })),
                6 => {
                    if let Some(&first) = order.first() {
                        self.model
                            .triangles
                            .extend(order[1..].windows(2).map(|w| tri([first, w[0], w[1]])));
                    }
                }
                _ => {}
            }
            if self.model.triangles.len() > MOST_TRIANGLES {
                self.model.triangles.truncate(MOST_TRIANGLES);
                self.model.cut = true;
            }
            let colour = p["material"].as_u64().and_then(|m| self.colour(m as usize));
            self.coloured |= colour.is_some();
            self.colours
                .resize(self.model.triangles.len(), colour.unwrap_or(crate::CLAY));
        }
    }

    /// A material's base colour, made sRGB; none when a texture paints it
    /// and the factor leaves it white.
    fn colour(&self, i: usize) -> Option<[u8; 3]> {
        let pbr = &self.doc["materials"][i]["pbrMetallicRoughness"];
        let f: Vec<f64> = pbr["baseColorFactor"]
            .as_array()?
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        if f.len() < 3 || (f[..3].iter().all(|&c| c >= 0.99) && !pbr["baseColorTexture"].is_null())
        {
            return None;
        }
        Some([0, 1, 2].map(|k| (f[k].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8))
    }

    /// An accessor's elements, each as its components' bytes.
    fn elements(&self, i: usize, most: usize) -> Result<Option<(Vec<&[u8]>, u64, bool)>, String> {
        let a = &self.doc["accessors"][i];
        let count = a["count"].as_u64().ok_or("an accessor with no count")? as usize;
        if count > most {
            return Ok(None);
        }
        let component = a["componentType"].as_u64().unwrap_or(0);
        let size = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Ok(None),
        };
        let n = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Ok(None),
        };
        let Some(view) = a["bufferView"].as_u64() else {
            return Ok(None);
        };
        let v = &self.doc["bufferViews"][view as usize];
        if !v["extensions"]["EXT_meshopt_compression"].is_null()
            || !v["extensions"]["KHR_meshopt_compression"].is_null()
        {
            return Ok(None);
        }
        let Some(Some(buffer)) = self
            .buffers
            .get(v["buffer"].as_u64().unwrap_or(u64::MAX) as usize)
        else {
            return Ok(None);
        };
        let start = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = v["byteLength"].as_u64().unwrap_or(0) as usize;
        let data = buffer
            .get(start..start.saturating_add(len))
            .ok_or("a view past its buffer")?;
        let element = size * n;
        let stride = v["byteStride"]
            .as_u64()
            .map_or(element, |s| s as usize)
            .max(element);
        let offset = a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for k in 0..count {
            let at = offset + k * stride;
            out.push(
                data.get(at..at + element)
                    .ok_or("an accessor past its view")?,
            );
        }
        Ok(Some((
            out,
            component,
            a["normalized"].as_bool().unwrap_or(false),
        )))
    }

    fn positions(&self, i: usize) -> Result<Option<Vec<[f32; 3]>>, String> {
        let Some((elements, component, normalized)) = self.elements(i, MOST_VERTICES)? else {
            return Ok(None);
        };
        let one = |b: &[u8]| -> f32 {
            match (component, normalized) {
                (5126, _) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                (5120, true) => (f32::from(b[0] as i8) / 127.0).max(-1.0),
                (5121, true) => f32::from(b[0]) / 255.0,
                (5122, true) => (f32::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0).max(-1.0),
                (5123, true) => f32::from(u16::from_le_bytes([b[0], b[1]])) / 65535.0,
                (5120, false) => f32::from(b[0] as i8),
                (5121, false) => f32::from(b[0]),
                (5122, false) => f32::from(i16::from_le_bytes([b[0], b[1]])),
                (5123, false) => f32::from(u16::from_le_bytes([b[0], b[1]])),
                _ => 0.0,
            }
        };
        let size = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        Ok(Some(
            elements
                .iter()
                .filter(|e| e.len() >= 3 * size)
                .map(|e| [0, 1, 2].map(|k| one(&e[k * size..])))
                .collect(),
        ))
    }

    fn indices(&self, i: usize) -> Result<Option<Vec<u32>>, String> {
        let Some((elements, component, _)) = self.elements(i, 3 * MOST_TRIANGLES)? else {
            return Ok(None);
        };
        Ok(Some(
            elements
                .iter()
                .map(|b| match component {
                    5121 => u32::from(b[0]),
                    5123 => u32::from(u16::from_le_bytes([b[0], b[1]])),
                    5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    _ => u32::MAX,
                })
                .collect(),
        ))
    }
}
