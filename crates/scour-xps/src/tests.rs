use std::io::Write as _;

use crate::Document;
use crate::page::entries;
use crate::paint::color;

/// An XPS held in memory: a sequence, a document, and `pages` in it.
fn xps(pages: &[&str], more: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut put = |name: &str, body: &[u8]| {
        zip.start_file(name, opts).unwrap();
        zip.write_all(body).unwrap();
    };
    put(
        "_rels/.rels",
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Type="http://schemas.microsoft.com/xps/2005/06/fixedrepresentation" Target="/FixedDocSeq.fdseq" Id="R0"/></Relationships>"#,
    );
    put(
        "FixedDocSeq.fdseq",
        br#"<FixedDocumentSequence xmlns="http://schemas.microsoft.com/xps/2005/06"><DocumentReference Source="Documents/1/FixedDoc.fdoc"/></FixedDocumentSequence>"#,
    );
    let refs: String = (1..=pages.len())
        .map(|n| format!(r#"<PageContent Source="Pages/{n}.fpage" Width="400" Height="300"/>"#))
        .collect();
    put(
        "Documents/1/FixedDoc.fdoc",
        format!(r#"<FixedDocument xmlns="http://schemas.microsoft.com/xps/2005/06">{refs}</FixedDocument>"#).as_bytes(),
    );
    for (n, body) in pages.iter().enumerate() {
        let page = format!(
            r#"<FixedPage xmlns="http://schemas.microsoft.com/xps/2005/06" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" Width="400" Height="300">{body}</FixedPage>"#
        );
        put(
            &format!("Documents/1/Pages/{}.fpage", n + 1),
            page.as_bytes(),
        );
    }
    for (name, body) in more {
        put(name, body);
    }
    zip.finish().unwrap();
    out.into_inner()
}

#[test]
fn pages_are_found_in_the_order_the_sequence_gives() {
    let doc = Document::from_bytes(xps(&["", "", ""], &[])).unwrap();
    assert_eq!(doc.len(), 3);
    assert_eq!(doc.pages[2].part, "Documents/1/Pages/3.fpage");
    assert_eq!(doc.pages[0].size, Some((400.0, 300.0)));
}

#[test]
fn a_path_is_drawn_with_its_fill_rule_and_stroke() {
    let mut doc = Document::from_bytes(xps(
        &[r##"<Path Data="F1 M 10,10 L 100,10 100,100 Z" Fill="#FF0000FF" Stroke="#80000000" StrokeThickness="2" StrokeDashArray="2 1"/>"##],
        &[],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert!(svg.contains(r##"<path d="M10 10L100 10 100 100Z" fill="#0000ff" fill-rule="nonzero" stroke="#000000" stroke-opacity="0.502" stroke-width="2""##), "{svg}");
    assert!(svg.contains(r#"stroke-dasharray="4 2""#), "{svg}");
    assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300""#));
}

#[test]
fn a_brush_kept_as_a_resource_is_found_by_its_key() {
    let mut doc = Document::from_bytes(xps(
        &[r##"<FixedPage.Resources><ResourceDictionary><SolidColorBrush x:Key="b0" Color="#00FF00"/><PathGeometry x:Key="g0" Figures="M 0,0 L 5,5 0,5 Z"/></ResourceDictionary></FixedPage.Resources><Path Data="{StaticResource g0}" Fill="{StaticResource b0}"/>"##],
        &[],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert!(svg.contains(r##"fill="#00ff00""##), "{svg}");
    assert!(svg.contains("M0 0"), "{svg}");
}

#[test]
fn a_gradient_is_written_where_the_page_says_it_lies() {
    let mut doc = Document::from_bytes(xps(
        &[r##"<Path Data="M 0,0 H 100 V 50 H 0 Z"><Path.Fill><RadialGradientBrush Center="50,25" GradientOrigin="50,25" RadiusX="50" RadiusY="25" MappingMode="Absolute"><RadialGradientBrush.GradientStops><GradientStop Color="#FFFFFFFF" Offset="0"/><GradientStop Color="#FF000000" Offset="1"/></RadialGradientBrush.GradientStops></RadialGradientBrush></Path.Fill></Path>"##],
        &[],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert!(svg.contains(r#"<radialGradient id="p1" gradientUnits="userSpaceOnUse" cx="50" cy="25" r="50" fx="50" fy="25""#), "{svg}");
    assert!(
        svg.contains(r#"gradientTransform="matrix(1 0 0 0.5 0 12.5)""#),
        "{svg}"
    );
    assert!(svg.contains(r##"fill="url(#p1)""##), "{svg}");
}

#[test]
fn a_canvas_carries_its_transform_clip_and_opacity() {
    let mut doc = Document::from_bytes(xps(
        &[r##"<Canvas RenderTransform="2,0,0,2,10,20" Clip="M 0,0 H 50 V 50 H 0 Z" Opacity="0.5"><Path Data="M 0,0 H 9 V 9 Z" Fill="#000"/></Canvas>"##],
        &[],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert!(
        svg.contains(r#"<g transform="matrix(2 0 0 2 10 20)" clip-path="url(#c1)" opacity="0.5">"#),
        "{svg}"
    );
    assert!(svg.contains(r#"<clipPath id="c1" clipPathUnits="userSpaceOnUse"><path d="M0 0H50V50H0Z" clip-rule="evenodd"/></clipPath>"#), "{svg}");
}

#[test]
fn a_picture_brush_is_laid_from_its_viewbox_to_its_viewport() {
    let png = {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 2, 2);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[255; 12]).unwrap();
        w.finish().unwrap();
        out
    };
    let mut doc = Document::from_bytes(xps(
        &[r##"<Path Data="M 0,0 H 40 V 40 H 0 Z"><Path.Fill><ImageBrush ImageSource="/Resources/a.png" Viewbox="0,0,2,2" ViewboxUnits="Absolute" Viewport="0,0,40,40" ViewportUnits="Absolute"/></Path.Fill></Path>"##],
        &[("Resources/a.png", &png)],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert!(svg.contains(r#"<image id="i"#), "{svg}");
    assert!(
        svg.contains(
            r#"width="2" height="2" preserveAspectRatio="none" href="data:image/png;base64,iVBOR"#
        ),
        "{svg}"
    );
    assert!(
        svg.contains(r#"transform="matrix(20 0 0 20 0 0)""#),
        "{svg}"
    );
}

#[test]
fn colours_are_read_in_every_form_xps_writes() {
    let c = color("#80FF0000").unwrap();
    assert_eq!((c.r, c.g, c.b), (255, 0, 0));
    assert!((c.alpha - 128.0 / 255.0).abs() < 1e-9);
    let sc = color("sc#1, 0.2140411, 0, 1").unwrap();
    assert_eq!((sc.r, sc.g, sc.b), (127, 0, 255));
    let cmyk = color("ContextColor /x.icc 1,0,1,0,0").unwrap();
    assert_eq!((cmyk.r, cmyk.g, cmyk.b), (255, 0, 255));
}

#[test]
fn indices_give_clusters_glyphs_advances_and_offsets() {
    let e = entries("(2:1)43,50;,30,5,-10;;12");
    assert_eq!(e.len(), 4);
    assert_eq!(e[0].cluster, Some((2, 1)));
    assert_eq!(e[0].glyph, Some(43));
    assert_eq!(e[0].advance, Some(50.0));
    assert_eq!(
        (e[1].glyph, e[1].advance, e[1].u, e[1].v),
        (None, Some(30.0), 5.0, -10.0)
    );
    assert_eq!(e[2], Default::default());
    assert_eq!(e[3].glyph, Some(12));
}

#[test]
fn an_embedded_font_is_read_back_from_its_obfuscation() {
    // Any font this machine has will do: obfuscated, then read as XPS reads it.
    let Some(path) = [
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists()) else {
        return;
    };
    let mut data = std::fs::read(path).unwrap();
    let name = "Resources/0B2DB9B8-3C88-4B3F-8F2A-8C7E5B1A9D10.odttf";
    let key: Vec<u8> = name[10..46]
        .chars()
        .filter_map(|c| c.to_digit(16))
        .map(|d| d as u8)
        .collect::<Vec<_>>()
        .chunks(2)
        .map(|p| p[0] * 16 + p[1])
        .collect();
    for i in 0..16 {
        data[i] ^= key[15 - i];
        data[i + 16] ^= key[15 - i];
    }
    let mut doc = Document::from_bytes(xps(
        &[&format!(r##"<Glyphs FontUri="/{name}" FontRenderingEmSize="20" OriginX="10" OriginY="50" UnicodeString="Ab" Fill="#FF000000" StyleSimulations="BoldSimulation"/>"##)],
        &[(name, &data)],
    ))
    .unwrap();
    let svg = doc.page_svg(0).unwrap();
    assert_eq!(svg.matches("<use href=\"#g").count(), 2, "{svg}");
    assert!(
        svg.contains(r##"<g fill="#000000" stroke="#000000""##),
        "{svg}"
    );
    assert!(
        svg.contains(r#"transform="matrix(0.009766 0 0 -0.009766 10 50)""#),
        "{svg}"
    );
}

#[test]
fn a_page_that_is_not_xml_is_written_blank_and_the_rest_keep_their_numbers() {
    let mut bytes = xps(
        &["", r##"<Path Data="M 0,0 H 9 V 9 Z" Fill="#000"/>"##],
        &[],
    );
    // The first page's part made nonsense.
    let at = bytes.windows(9).position(|w| w == b"<FixedPag").unwrap();
    bytes[at] = b'!';
    let dir = std::env::temp_dir().join(format!("scour-xps-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.xps");
    std::fs::write(&file, &bytes).unwrap();
    assert_eq!(crate::write_pages(&file, &dir), Some(2));
    let first = std::fs::read_to_string(dir.join("1.svg")).unwrap();
    let second = std::fs::read_to_string(dir.join("2.svg")).unwrap();
    assert!(!first.contains("<path"));
    assert!(second.contains("<path"));
    for f in ["a.xps", "1.svg", "2.svg"] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }
    std::fs::remove_dir(&dir).unwrap();
}
