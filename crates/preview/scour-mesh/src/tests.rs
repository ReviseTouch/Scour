use super::*;

/// A cube from -1 to 1: its corners, and its faces as quads turning
/// counter-clockwise seen from outside.
const CORNERS: [[f32; 3]; 8] = [
    [-1., -1., -1.],
    [1., -1., -1.],
    [1., 1., -1.],
    [-1., 1., -1.],
    [-1., -1., 1.],
    [1., -1., 1.],
    [1., 1., 1.],
    [-1., 1., 1.],
];
const QUADS: [[u32; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 4, 7, 3],
    [1, 2, 6, 5],
];

fn cube_triangles() -> Vec<[u32; 3]> {
    QUADS
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .collect()
}

fn is_cube(m: &Model) {
    let got = m.measure().unwrap();
    assert_eq!(got.size, [2.0, 2.0, 2.0], "{}", m.kind);
    assert_eq!(got.closed, Some(true), "{}", m.kind);
    assert_eq!(got.corners, 8, "{}", m.kind);
    assert!((got.area - 24.0).abs() < 1e-6, "{}", m.kind);
    assert!((got.volume.unwrap() - 8.0).abs() < 1e-6, "{}", m.kind);
}

fn binary_stl() -> Vec<u8> {
    let mut b = b"solid made by a test".to_vec();
    b.resize(80, 0);
    let t = cube_triangles();
    b.extend_from_slice(&(t.len() as u32).to_le_bytes());
    for tri in t {
        b.extend_from_slice(&[0; 12]);
        for i in tri {
            for v in CORNERS[i as usize] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        b.extend_from_slice(&[0, 0]);
    }
    b
}

#[test]
fn an_stl_is_welded_into_a_closed_cube_binary_or_text() {
    let m = read(&binary_stl(), "stl").unwrap();
    assert_eq!(m.kind, "binary STL");
    assert_eq!(m.triangles.len(), 12);
    assert_eq!(m.vertices.len(), 8);
    assert!(m.facts.iter().any(|(_, v)| v == "made by a test"));
    is_cube(&m);

    let mut text = String::from("solid box\n");
    for t in cube_triangles() {
        text.push_str("  facet normal 0 0 0\n    outer loop\n");
        for i in t {
            let p = CORNERS[i as usize];
            text.push_str(&format!("      vertex {} {} {}\n", p[0], p[1], p[2]));
        }
        text.push_str("    endloop\n  endfacet\n");
    }
    text.push_str("endsolid box\n");
    let m = read(text.as_bytes(), "stl").unwrap();
    assert_eq!(m.kind, "text STL");
    assert_eq!(m.name.as_deref(), Some("box"));
    is_cube(&m);

    // A binary file whose header says `solid` is still binary.
    let mut b = binary_stl();
    b[..5].copy_from_slice(b"solid");
    assert_eq!(read(&b, "stl").unwrap().kind, "binary STL");
    assert!(read(b"0123456789", "stl").is_err());
}

#[test]
fn an_obj_reads_polygons_relative_corners_and_says_its_parts() {
    let mut text = String::from("# made by hand\nmtllib box.mtl\no box\n");
    for p in CORNERS {
        text.push_str(&format!("v {} {} {}\n", p[0], p[1], p[2]));
    }
    text.push_str("vn 0 0 1\nusemtl red\n");
    // Quads, the last two written back from the last corner.
    for q in &QUADS[..4] {
        text.push_str(&format!(
            "f {}/1/1 {}/1/1 {}/1/1 {}/1/1\n",
            q[0] + 1,
            q[1] + 1,
            q[2] + 1,
            q[3] + 1
        ));
    }
    for q in &QUADS[4..] {
        let r = q.map(|i| i as i64 - 8);
        text.push_str(&format!("f {} {} {} {}\n", r[0], r[1], r[2], r[3]));
    }
    let m = read(text.as_bytes(), "obj").unwrap();
    assert_eq!(m.triangles.len(), 12);
    assert_eq!(m.up, Up::Y);
    is_cube(&m);
    let fact = |k: &str| {
        m.facts
            .iter()
            .find(|(l, _)| *l == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(fact("Objects"), Some("1"));
    assert_eq!(fact("Materials"), Some("red"));
    assert_eq!(fact("Material library"), Some("box.mtl"));

    // What a compiler writes under the same name.
    assert!(read(b"\x64\x86\x03\x00garbage", "obj").is_err());
    assert!(read(b"just some words\n", "obj").is_err());
}

#[test]
fn a_ply_in_text_with_coloured_faces_and_in_binary_as_a_cloud() {
    let mut text = String::from(
        "ply\nformat ascii 1.0\ncomment scanned\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\n\
         element face 6\nproperty list uchar int vertex_indices\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
    );
    for p in CORNERS {
        text.push_str(&format!("{} {} {}\n", p[0], p[1], p[2]));
    }
    for q in QUADS {
        text.push_str(&format!("4 {} {} {} {} 255 0 0\n", q[0], q[1], q[2], q[3]));
    }
    let m = read(text.as_bytes(), "ply").unwrap();
    assert_eq!(m.kind, "PLY (text)");
    is_cube(&m);
    assert_eq!(m.colours, vec![[255, 0, 0]; 12]);
    assert!(m.facts.contains(&("Comment", "scanned".to_owned())));

    for (format, big) in [("binary_little_endian", false), ("binary_big_endian", true)] {
        let mut b = format!(
            "ply\nformat {format} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
             property uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n"
        )
        .into_bytes();
        for (k, p) in [[0f32, 0., 0.], [1., 0., 0.], [0., 2., 0.]]
            .iter()
            .enumerate()
        {
            for v in p {
                b.extend_from_slice(&if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                });
            }
            b.extend_from_slice(&[k as u8 * 100, 50, 10]);
        }
        let m = read(&b, "ply").unwrap();
        assert!(m.is_cloud());
        assert_eq!(m.vertices[2], [0., 2., 0.]);
        assert_eq!(m.colours[1], [100, 50, 10]);
        assert_eq!(m.measure().unwrap().size, [1.0, 2.0, 0.0]);
    }
}

#[test]
fn an_off_reads_its_counts_and_colours_and_a_switched_off_file_is_not_one() {
    let mut text = String::from("COFF\n# a cube\n8 6 12\n");
    for p in CORNERS {
        text.push_str(&format!("{} {} {}\n", p[0], p[1], p[2]));
    }
    for q in QUADS {
        text.push_str(&format!("4 {} {} {} {} 0 0 1.0\n", q[0], q[1], q[2], q[3]));
    }
    let m = read(text.as_bytes(), "off").unwrap();
    is_cube(&m);
    assert_eq!(m.colours[0], [0, 0, 255]);
    assert!(read(b"server {\n  listen 80;\n}\n", "off").is_err());

    // Each corner its colour, after its normal.
    let mut text = String::from("CNOFF\n8 6 0\n");
    for p in CORNERS {
        text.push_str(&format!("{} {} {} 0 0 1 255 128 0 255\n", p[0], p[1], p[2]));
    }
    for q in QUADS {
        text.push_str(&format!("4 {} {} {} {}\n", q[0], q[1], q[2], q[3]));
    }
    let m = read(text.as_bytes(), "off").unwrap();
    assert_eq!(m.colours, vec![[255, 128, 0]; 12]);
}

fn zip_of(parts: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write as _;
    let mut out = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut out);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts {
        z.start_file(*name, opts).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    out.into_inner()
}

fn mesh_xml() -> String {
    let mut s = String::from("<mesh><vertices>");
    for p in CORNERS {
        s.push_str(&format!(
            "<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>",
            p[0], p[1], p[2]
        ));
    }
    s.push_str("</vertices><triangles>");
    for (k, t) in cube_triangles().iter().enumerate() {
        s.push_str(&format!(
            "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" p1=\"{}\"/>",
            t[0],
            t[1],
            t[2],
            k % 2
        ));
    }
    s.push_str("</triangles></mesh>");
    s
}

#[test]
fn a_3mf_places_objects_within_objects_and_parts_it_points_at() {
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;
    let object = format!(
        r##"<?xml version="1.0"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>
        <basematerials id="5"><base name="red" displaycolor="#FF0000"/><base name="blue" displaycolor="#0000FFFF"/></basematerials>
        <object id="1" type="model" pid="5" pindex="0">{}</object></resources><build/></model>"##,
        mesh_xml()
    );
    let root = r#"<?xml version="1.0"?><model unit="centimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
        <metadata name="Title">Two boxes &amp; more</metadata><metadata name="Application">A slicer</metadata>
        <resources><object id="2" type="model"><components>
          <component p:path="/3D/Objects/box.model" objectid="1" transform="1 0 0 0 1 0 0 0 1 10 0 0"/>
          <component p:path="/3D/Objects/box.model" objectid="1"/>
        </components></object></resources>
        <build><item objectid="2" transform="1 0 0 0 1 0 0 0 1 0 0 5"/></build></model>"#;
    let b = zip_of(&[
        ("_rels/.rels", rels),
        ("3D/3dmodel.model", root),
        ("3D/Objects/box.model", &object),
    ]);
    let m = read(&b, "3mf").unwrap();
    assert_eq!(m.name.as_deref(), Some("Two boxes & more"));
    assert_eq!(m.unit, Some("cm"));
    assert!(m.facts.contains(&("Application", "A slicer".to_owned())));
    assert_eq!(m.triangles.len(), 24);
    let (lo, hi) = m.bounds().unwrap();
    // The first moved 10 along x, both 5 up by the build.
    assert_eq!((lo, hi), ([-1., -1., 4.], [11., 1., 6.]));
    assert_eq!(m.colours[0], [255, 0, 0]);
    assert_eq!(m.colours[1], [0, 0, 255]);
}

/// A binary glTF: one triangle, its node moved and scaled, its material red.
fn glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [0f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0u16, 1, 2, 0] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let json = r#"{"asset":{"version":"2.0","generator":"a test"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"children":[1],"translation":[0,0,5]},{"mesh":0,"scale":[2,2,2]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                     {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
        "buffers":[{"byteLength":44}]}"#;
    let mut j = json.as_bytes().to_vec();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut b = b"glTF".to_vec();
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&((12 + 8 + j.len() + 8 + bin.len()) as u32).to_le_bytes());
    b.extend_from_slice(&(j.len() as u32).to_le_bytes());
    b.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    b.extend_from_slice(&j);
    b.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    b.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    b.extend_from_slice(&bin);
    b
}

#[test]
fn a_gltf_places_its_meshes_by_their_nodes() {
    let m = read(&glb(), "glb").unwrap();
    assert_eq!(m.kind, "glTF 2.0 (binary)");
    assert_eq!(m.triangles.len(), 1);
    assert_eq!(m.vertices[1], [2., 0., 5.]);
    assert_eq!(m.colours, vec![[255, 0, 0]]);
    assert!(m.facts.contains(&("Generator", "a test".to_owned())));

    // The same in text, its buffer a data URI; and one whose buffer is beside it.
    let json = r#"{"asset":{"version":"2.0"},"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}]}"#;
    let m = read(json.as_bytes(), "gltf").unwrap();
    assert_eq!(m.triangles.len(), 1);
    assert_eq!(m.vertices[2], [0., 1., 0.]);
    let beside = json.replace(
        "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
        "box.bin",
    );
    let m = read(beside.as_bytes(), "gltf").unwrap();
    assert!(m.triangles.is_empty());
    assert_eq!(m.unread, vec!["box.bin, the buffer beside it".to_owned()]);
    assert!(draw(&m, 200).is_none());
}

#[test]
fn a_3ds_reads_its_objects_meshes() {
    let chunk = |id: u16, body: &[u8]| {
        let mut c = id.to_le_bytes().to_vec();
        c.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
        c.extend_from_slice(body);
        c
    };
    let mut corners = (CORNERS.len() as u16).to_le_bytes().to_vec();
    for p in CORNERS {
        for v in p {
            corners.extend_from_slice(&v.to_le_bytes());
        }
    }
    let t = cube_triangles();
    let mut faces = (t.len() as u16).to_le_bytes().to_vec();
    for tri in t {
        for i in tri {
            faces.extend_from_slice(&(i as u16).to_le_bytes());
        }
        faces.extend_from_slice(&[0, 0]);
    }
    let mesh = chunk(
        0x4100,
        &[chunk(0x4110, &corners), chunk(0x4120, &faces)].concat(),
    );
    let object = chunk(0x4000, &[b"Box\0".as_slice(), &mesh].concat());
    let file = chunk(0x4D4D, &chunk(0x3D3D, &object));
    let m = read(&file, "3ds").unwrap();
    is_cube(&m);
    assert!(m.facts.contains(&("Objects", "Box".to_owned())));
    assert!(read(b"NCSD and then a game", "3ds").is_err());
}

fn white(p: &Picture, x: u32, y: u32) -> bool {
    let at = ((y * p.width + x) * 3) as usize;
    p.rgb[at..at + 3] == [255, 255, 255]
}

#[test]
fn a_cube_is_drawn_in_the_middle_with_paper_around_it() {
    let m = read(&binary_stl(), "stl").unwrap();
    let p = draw(&m, 400).unwrap();
    assert_eq!(p.width, 400);
    assert!((200..=400).contains(&p.height));
    assert_eq!(p.rgb.len(), (p.width * p.height * 3) as usize);
    assert!(white(&p, 0, 0) && white(&p, p.width - 1, p.height - 1));
    assert!(!white(&p, p.width / 2, p.height / 2));
    // Lit from above: the top is lighter than the side facing away from it.
    let inked = p.rgb.chunks(3).filter(|c| c[0] < 255).count();
    assert!(inked > (p.width * p.height / 4) as usize, "{inked}");

    // Coloured faces keep their colour, shaded.
    let mut red = m.clone();
    red.colours = vec![[220, 20, 20]; red.triangles.len()];
    let p = draw(&red, 200).unwrap();
    let at = ((p.height / 2 * p.width + p.width / 2) * 3) as usize;
    assert!(p.rgb[at] > 2 * p.rgb[at + 1], "{:?}", &p.rgb[at..at + 3]);

    // A cloud is drawn as points.
    let cloud = Model {
        vertices: CORNERS.to_vec(),
        ..Model::default()
    };
    let p = draw(&cloud, 200).unwrap();
    assert!(p.rgb.chunks(3).any(|c| c[0] < 250));
    assert!(draw(&Model::default(), 200).is_none());
}

#[test]
fn what_points_past_its_corners_is_dropped_not_drawn() {
    let mut m = Model::new("test", Up::Z);
    m.vertices = vec![[0., 0., 0.], [1., 0., 0.], [0., f32::NAN, 0.]];
    m.triangles = vec![[0, 1, 2], [0, 1, 9], [0, 0, 1]];
    m.colours = vec![[1, 2, 3]; 3];
    m.settle();
    assert_eq!(m.triangles, vec![[0, 1, 2]]);
    assert_eq!(m.vertices[2], [0., 0., 0.]);
    assert_eq!(m.colours, vec![[1, 2, 3]]);
}

#[test]
fn lengths_are_written_with_a_few_figures() {
    assert_eq!(length(2.0), "2");
    assert_eq!(length(12.3456), "12.35");
    assert_eq!(length(123.456), "123.5");
    assert_eq!(length(0.000_25), "0.0003");
    assert_eq!(length(2500.4), "2500");
}
