//! A 3D model (STL, OBJ, PLY, OFF, 3MF, glTF, 3DS) as a flow: drawn from
//! above and to one side, and what it measures — its size in the file's
//! unit, its surface, whether it is closed and what it then holds — with what
//! the file says of itself. Read and drawn by `scour-mesh`.

use scour_flow::{Align, Flow};
use scour_mesh::{Model, Up, grouped, length};

use crate::build::Builder;

/// The picture's width in pixels, and the pixels an em is drawn at.
const WIDTH: u32 = 960;
const EM: f32 = 13.0;

/// The model in `bytes`, by the reader its extension's row names.
pub fn flow(bytes: &[u8], like: &str) -> Result<Flow, String> {
    let model = scour_mesh::read(bytes, like)?;
    let measure = model.measure();
    let mut b = Builder::default();
    if let Some(name) = model
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        b.heading(2);
        b.words(name, false);
        b.end_heading();
    }
    let unit = model.unit.map(|u| format!(" {u}")).unwrap_or_default();
    let size = measure.map(|m| sized(&model, m.size).map(length).join(" × ") + &unit);
    // A glTF whose buffers are beside it has nothing to count.
    let mut said = vec![model.kind.clone()];
    said.extend(counted(&model));
    said.extend(size.clone());
    b.caption(&said.join(" · "));
    if let Some(p) = scour_mesh::draw(&model, WIDTH) {
        let png = png_of(&p)?;
        b.picture(&png, Some((p.width as f32 / EM, p.height as f32 / EM)));
    }

    let mut rows: Vec<(&str, String)> = vec![("Format", model.kind.clone())];
    if !model.is_cloud() {
        rows.push(("Triangles", grouped(model.triangles.len())));
        if let Some(m) = measure {
            rows.push(("Corners", grouped(m.corners)));
        }
    } else if !model.vertices.is_empty() {
        rows.push(("Points", grouped(model.vertices.len())));
    }
    if let Some(s) = size {
        rows.push(("Width × depth × height", s));
    }
    if let Some(m) = measure.filter(|_| !model.is_cloud()) {
        let squared = model.unit.map(|u| format!(" {u}²")).unwrap_or_default();
        let cubed = model.unit.map(|u| format!(" {u}³")).unwrap_or_default();
        rows.push(("Surface", length(m.area) + &squared));
        match m.closed {
            Some(true) => {
                rows.push(("Closed", "yes: every edge joins two triangles".into()));
                if let Some(v) = m.volume {
                    rows.push(("Volume", length(v) + &cubed));
                }
            }
            Some(false) => rows.push(("Closed", "no: it has open edges".into())),
            None => {}
        }
    }
    rows.extend(model.facts.iter().cloned());
    if b.table(vec![Align::Left, Align::Left]) {
        for (label, value) in rows {
            b.row(false);
            b.cell();
            b.words(label, false);
            b.cell();
            b.words(&value, false);
        }
        b.end_table();
    }
    for what in &model.unread {
        b.caption(&format!("Not read: {what}."));
    }
    if model.cut {
        b.caption(&format!(
            "Read up to {} triangles; what follows is not drawn.",
            grouped(scour_mesh::MOST_TRIANGLES)
        ));
    }
    Ok(b.finish())
}

/// Width, depth and height: the file's axes turned so that up is up.
fn sized(model: &Model, size: [f64; 3]) -> [f64; 3] {
    match model.up {
        Up::Z => size,
        Up::Y => [size[0], size[2], size[1]],
    }
}

fn counted(model: &Model) -> Option<String> {
    Some(if model.vertices.is_empty() {
        return None;
    } else if model.is_cloud() {
        format!("{} points", grouped(model.vertices.len()))
    } else if model.triangles.len() == 1 {
        "1 triangle".into()
    } else {
        format!("{} triangles", grouped(model.triangles.len()))
    })
}

fn png_of(p: &scour_mesh::Picture) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, p.width, p.height);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&p.rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(4_194_304), "4,194,304");
    }

    #[test]
    fn a_triangle_flows_as_its_picture_and_its_measure() {
        let text = "solid one\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\n\
                    vertex 0 5 0\nendloop\nendfacet\nendsolid one\n";
        let flow = flow(text.as_bytes(), "stl").unwrap();
        let json = serde_json::to_string(&flow).unwrap();
        assert!(json.contains("\"one\""), "{json}");
        assert!(
            json.contains("text STL · 1 triangle · 10 × 5 × 0"),
            "{json}"
        );
        assert!(json.contains("image/png"), "{json}");
        assert!(json.contains("no: it has open edges"), "{json}");
        assert!(flow_err("solid\nnot a model\n"));
    }

    fn flow_err(text: &str) -> bool {
        flow(text.as_bytes(), "obj").is_err()
    }
}
