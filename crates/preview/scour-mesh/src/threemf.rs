//! 3MF, the 3D printing consortium's format: a ZIP whose model part is XML
//! — objects holding a mesh or other objects, placed by the build. A
//! slicer's project (PrusaSlicer, Bambu Studio, Cura) keeps each object in
//! a part of its own and points at it (the production extension's `path`).

use std::collections::HashMap;
use std::io::{Cursor, Read};

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

use crate::{MOST_TRIANGLES, MOST_VERTICES, Model, Up};

/// A part read whole is no larger than this.
const MOST_PART: u64 = 512 << 20;
/// How deep objects may hold objects, and how many parts a model may name.
const MOST_DEPTH: usize = 16;
const MOST_PARTS: usize = 256;

/// A placement: a 3×3 matrix and a move, `x y z 1` times it, as 3MF writes it.
type Place = [f32; 12];
const STILL: Place = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];

fn place(t: &Place, p: [f32; 3]) -> [f32; 3] {
    [
        p[0] * t[0] + p[1] * t[3] + p[2] * t[6] + t[9],
        p[0] * t[1] + p[1] * t[4] + p[2] * t[7] + t[10],
        p[0] * t[2] + p[1] * t[5] + p[2] * t[8] + t[11],
    ]
}

/// `inner` then `outer`.
fn then(inner: &Place, outer: &Place) -> Place {
    let mut r = [0f32; 12];
    for row in 0..4 {
        for col in 0..3 {
            let a = |k: usize| {
                if row < 3 {
                    inner[row * 3 + k]
                } else {
                    inner[9 + k]
                }
            };
            r[row * 3 + col] = a(0) * outer[col]
                + a(1) * outer[3 + col]
                + a(2) * outer[6 + col]
                + if row == 3 { outer[9 + col] } else { 0.0 };
        }
    }
    r
}

#[derive(Debug, Default)]
struct Object {
    vertices: Vec<[f32; 3]>,
    /// Corners, and a material group and index when the triangle names one.
    triangles: Vec<([u32; 3], Option<(u32, u32)>)>,
    /// Objects within it: id, placement, the part they are in.
    components: Vec<(u32, Place, Option<String>)>,
    material: Option<(u32, u32)>,
}

#[derive(Debug, Default)]
struct Part {
    objects: HashMap<u32, Object>,
    /// Colours by material group, in order.
    colours: HashMap<u32, Vec<[u8; 3]>>,
    build: Vec<(u32, Place, Option<String>)>,
    unit: Option<String>,
    metadata: Vec<(String, String)>,
}

pub(crate) fn read(b: &[u8]) -> Result<Model, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(b)).map_err(|e| e.to_string())?;
    let root = root_part(&mut zip).unwrap_or_else(|| "3D/3dmodel.model".to_owned());
    let mut parts: HashMap<String, Part> = HashMap::new();
    let first = part(&mut zip, &root).ok_or("a 3MF with no model part")?;
    let mut m = Model::new("3MF", Up::Z);
    m.unit = Some(match first.unit.as_deref().unwrap_or("millimeter") {
        "micron" => "µm",
        "centimeter" => "cm",
        "inch" => "in",
        "foot" => "ft",
        "meter" => "m",
        _ => "mm",
    });
    for (name, value) in &first.metadata {
        let label = match name.rsplit(':').next().unwrap_or(name) {
            "Title" => "Title",
            "Designer" => "Designer",
            "Description" => "Description",
            "Copyright" => "Copyright",
            "Application" => "Application",
            "CreationDate" => "Created",
            "ModificationDate" => "Modified",
            _ => continue,
        };
        if label == "Title" {
            m.name = Some(value.clone());
        } else if !value.is_empty() {
            m.facts.push((label, value.chars().take(300).collect()));
        }
    }
    let build = first.build.clone();
    parts.insert(root.clone(), first);
    let mut placed = 0usize;
    for (id, at, path) in build {
        let path = path.unwrap_or_else(|| root.clone());
        add(&mut zip, &mut parts, &mut m, &path, id, at, 0);
        placed += 1;
    }
    if placed > 1 {
        m.facts.push(("Items placed", crate::grouped(placed)));
    }
    if parts.len() > 1 {
        m.facts.push(("Model parts", parts.len().to_string()));
    }
    if m.triangles.is_empty() {
        return Err("a 3MF with no triangles placed".into());
    }
    Ok(m)
}

/// The object `id` of part `path`, placed by `at`, and what it holds.
fn add(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    parts: &mut HashMap<String, Part>,
    m: &mut Model,
    path: &str,
    id: u32,
    at: Place,
    depth: usize,
) {
    if depth > MOST_DEPTH || m.cut {
        return;
    }
    if !parts.contains_key(path) {
        if parts.len() >= MOST_PARTS {
            return;
        }
        let Some(p) = part(zip, path) else {
            m.unread.push(format!("{path}, named and not in the file"));
            parts.insert(path.to_owned(), Part::default());
            return;
        };
        parts.insert(path.to_owned(), p);
    }
    let Some(object) = parts.get(path).and_then(|p| p.objects.get(&id)) else {
        return;
    };
    let components = object.components.clone();
    if !object.vertices.is_empty() {
        let part = &parts[path];
        let start = m.vertices.len() as u32;
        if m.vertices.len() + object.vertices.len() > MOST_VERTICES {
            m.cut = true;
            return;
        }
        m.vertices
            .extend(object.vertices.iter().map(|&p| place(&at, p)));
        let coloured = !part.colours.is_empty();
        for (t, material) in &object.triangles {
            if m.triangles.len() >= MOST_TRIANGLES {
                m.cut = true;
                break;
            }
            m.triangles.push(t.map(|i| start.saturating_add(i)));
            if coloured {
                let c = material
                    .or(object.material)
                    .and_then(|(group, index)| {
                        part.colours.get(&group)?.get(index as usize).copied()
                    })
                    .unwrap_or(crate::CLAY);
                m.colours.resize(m.triangles.len() - 1, crate::CLAY);
                m.colours.push(c);
            }
        }
        if !m.colours.is_empty() {
            m.colours.resize(m.triangles.len(), crate::CLAY);
        }
    }
    for (child, inner, child_path) in components {
        let child_path = child_path.unwrap_or_else(|| path.to_owned());
        add(
            zip,
            parts,
            m,
            &child_path,
            child,
            then(&inner, &at),
            depth + 1,
        );
    }
}

/// Where the package's relationships say its model is.
fn root_part(zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Option<String> {
    let rels = whole(zip, "_rels/.rels")?;
    let rels = String::from_utf8(rels).ok()?;
    let mut reader = quick_xml::Reader::from_str(&rels);
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Relationship" => {
                let kind = attr(&e, "Type").unwrap_or_default();
                if kind.ends_with("/3dmodel") {
                    return attr(&e, "Target").map(|t| t.trim_start_matches('/').to_owned());
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn whole(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let name = name.trim_start_matches('/');
    let mut f = zip.by_name(name).ok()?;
    if f.size() > MOST_PART {
        return None;
    }
    let mut out = Vec::with_capacity(f.size() as usize);
    (&mut f).take(MOST_PART).read_to_end(&mut out).ok()?;
    Some(out)
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| {
            a.normalized_value(XmlVersion::Implicit1_0)
                .map(|v| v.into_owned())
                .unwrap_or_else(|_| a.value.clone().into_owned())
        })
}

/// A number attribute, read without building a string.
fn num<T: std::str::FromStr>(e: &BytesStart<'_>, name: &str) -> Option<T> {
    let a = e
        .attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)?;
    a.value.trim().parse().ok()
}

fn transform(e: &BytesStart<'_>) -> Place {
    let Some(t) = attr(e, "transform") else {
        return STILL;
    };
    let v: Vec<f32> = t
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    v.try_into().unwrap_or(STILL)
}

/// `#RRGGBB` or `#RRGGBBAA`.
fn colour(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().strip_prefix('#')?;
    let byte = |k: usize| u8::from_str_radix(h.get(k..k + 2)?, 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn part(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Part> {
    let xml = String::from_utf8(whole(zip, name)?).ok()?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut p = Part::default();
    let mut object: Option<(u32, Object)> = None;
    let mut group: Option<u32> = None;
    // A metadata element's name and its text so far.
    let mut metadata: Option<(String, String)> = None;
    let mut vertices = 0usize;
    loop {
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(event, Event::Empty(_));
                match e.local_name().as_ref() {
                    "model" => p.unit = attr(e, "unit"),
                    "metadata" if !empty => metadata = attr(e, "name").map(|n| (n, String::new())),
                    "object" => {
                        let id = num(e, "id").unwrap_or(0);
                        let material = num(e, "pid").map(|g| (g, num(e, "pindex").unwrap_or(0)));
                        let o = Object {
                            material,
                            ..Object::default()
                        };
                        if empty {
                            p.objects.insert(id, o);
                        } else {
                            object = Some((id, o));
                        }
                    }
                    "vertex" => {
                        if let Some((_, o)) = object.as_mut() {
                            vertices += 1;
                            if vertices <= MOST_VERTICES {
                                let at = |n: &str| num::<f32>(e, n).unwrap_or(0.0);
                                o.vertices.push([at("x"), at("y"), at("z")]);
                            }
                        }
                    }
                    "triangle" => {
                        if let Some((_, o)) = object.as_mut()
                            && o.triangles.len() < MOST_TRIANGLES
                        {
                            let at = |n: &str| num::<u32>(e, n).unwrap_or(u32::MAX);
                            let material = num(e, "pid")
                                .or(o.material.map(|(g, _)| g))
                                .zip(num(e, "p1"));
                            o.triangles.push(([at("v1"), at("v2"), at("v3")], material));
                        }
                    }
                    "component" => {
                        if let Some((_, o)) = object.as_mut() {
                            o.components.push((
                                num(e, "objectid").unwrap_or(0),
                                transform(e),
                                attr(e, "path"),
                            ));
                        }
                    }
                    "item" => p.build.push((
                        num(e, "objectid").unwrap_or(0),
                        transform(e),
                        attr(e, "path"),
                    )),
                    "basematerials" | "colorgroup" => {
                        group = num(e, "id");
                        if let Some(g) = group {
                            p.colours.entry(g).or_default();
                        }
                    }
                    "base" => {
                        if let Some(g) = group {
                            let c = attr(e, "displaycolor")
                                .and_then(|s| colour(&s))
                                .unwrap_or(crate::CLAY);
                            p.colours.entry(g).or_default().push(c);
                        }
                    }
                    "color" => {
                        if let Some(g) = group {
                            let c = attr(e, "color")
                                .and_then(|s| colour(&s))
                                .unwrap_or(crate::CLAY);
                            p.colours.entry(g).or_default().push(c);
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) => {
                if let Some((_, text)) = metadata.as_mut()
                    && text.len() < 4096
                {
                    text.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(r) => {
                if let Some((_, text)) = metadata.as_mut() {
                    match r.resolve_char_ref() {
                        Ok(Some(c)) => text.push(c),
                        _ => text.push_str(
                            quick_xml::escape::resolve_predefined_entity(
                                &r.xml_content(XmlVersion::Implicit1_0),
                            )
                            .unwrap_or(""),
                        ),
                    }
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "object" => {
                    if let Some((id, o)) = object.take() {
                        p.objects.insert(id, o);
                    }
                }
                "basematerials" | "colorgroup" => group = None,
                "metadata" => {
                    if let Some((name, text)) = metadata.take() {
                        p.metadata.push((name, text.trim().to_owned()));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Some(p)
}
