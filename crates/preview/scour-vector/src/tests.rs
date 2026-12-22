//! Metafiles built record by record, and what each draws.

use super::*;

/// An EMF: its header, then `records` as they are, then its end.
fn emf(frame: [i32; 4], records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut header = vec![0u8; 108];
    header[0..4].copy_from_slice(&1u32.to_le_bytes());
    header[4..8].copy_from_slice(&108u32.to_le_bytes());
    for (i, v) in [0, 0, 100, 100].iter().chain(frame.iter()).enumerate() {
        header[8 + i * 4..12 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    header[40..44].copy_from_slice(b" EMF");
    header[44..48].copy_from_slice(&0x10000u32.to_le_bytes());
    // A device of 1,000 pixels across 100 millimetres: ten to the millimetre.
    for (at, v) in [(72, 1000i32), (76, 1000), (80, 100), (84, 100)] {
        header[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&header);
    for r in records {
        out.extend_from_slice(r);
    }
    out.extend_from_slice(&rec(14, &[0, 0, 16]));
    out
}

/// A record of `kind` with 32-bit `params`.
fn rec(kind: u32, params: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&((8 + params.len() * 4) as u32).to_le_bytes());
    for p in params {
        out.extend_from_slice(&p.to_le_bytes());
    }
    out
}

#[test]
fn a_rectangle_in_a_pen_and_a_brush() {
    let file = emf(
        [0, 0, 1000, 1000],
        &[
            rec(38, &[1, 0, 3, 0, 0x0000ff]),
            rec(37, &[1]),
            rec(39, &[2, 0, 0x00ff00, 0]),
            rec(37, &[2]),
            rec(43, &[10, 10, 90, 60]),
        ],
    );
    assert!(is_emf(&file) && is_metafile(&file));
    let d = draw(&file).expect("drawn");
    // 10 mm by 10 mm, at 96 to the inch.
    assert!((d.width - 37.795).abs() < 0.01, "{}", d.width);
    assert!(d.svg.contains(r#"viewBox="0 0 100 100""#), "{}", d.svg);
    assert!(
        d.svg
            .contains(r##"<path d="M10 10L90 10L90 60L10 60Z" fill="#00ff00""##),
        "{}",
        d.svg
    );
    assert!(
        d.svg.contains(r##"stroke="#ff0000" stroke-width="3""##),
        "{}",
        d.svg
    );
}

#[test]
fn a_page_in_hundredths_of_a_millimetre_is_turned_up_the_right_way() {
    // MM_HIMETRIC: y goes up, and 100 units are a millimetre, ten pixels.
    let file = emf(
        [0, 0, 1000, 1000],
        &[
            rec(17, &[3]),
            rec(12, &[0, 100]),
            rec(43, &[100, -100, 500, -300]),
        ],
    );
    let d = draw(&file).unwrap();
    assert!(
        d.svg.contains(r#"d="M10 110L50 110L50 130L10 130Z""#),
        "{}",
        d.svg
    );
}

#[test]
fn text_is_placed_at_its_spacing_in_its_font() {
    let mut font = vec![1i32, -20, 0, 0, 0, 700];
    // Italic, no underline or strike, charset 0, pitch and family: a face of
    // "Arial" in UTF-16, padded to 32 characters.
    font.push(1);
    font.push(0);
    let mut face = [0u16; 32];
    for (i, c) in "Arial".encode_utf16().enumerate() {
        face[i] = c;
    }
    for pair in face.chunks(2) {
        font.push(i32::from(pair[0]) | (i32::from(pair[1]) << 16));
    }
    let text: Vec<u16> = "Hi".encode_utf16().collect();
    // EMRTEXT at 36: reference, two characters at 76, no options, no
    // rectangle, spacing at 80.
    let mut t = vec![0, 0, 0, 0, 1, 0, 0, 10, 50, 2, 76, 0, 0, 0, 0, 0, 80];
    t.push(i32::from(text[0]) | (i32::from(text[1]) << 16));
    t.extend_from_slice(&[12, 9]);
    let file = emf(
        [0, 0, 1000, 1000],
        &[rec(82, &font), rec(37, &[1]), rec(22, &[24]), rec(84, &t)],
    );
    let d = draw(&file).unwrap();
    assert!(
        d.svg
            .contains(r#"font-family="'Arial', 'Liberation Sans', 'DejaVu Sans', sans-serif""#),
        "{}",
        d.svg
    );
    assert!(
        d.svg
            .contains(r#"font-size="20" font-weight="700" font-style="italic""#),
        "{}",
        d.svg
    );
    assert!(
        d.svg.contains(r#"translate(10 50)"#) && d.svg.contains(r#"x="0 12">Hi</text>"#),
        "{}",
        d.svg
    );
}

#[test]
fn a_clip_holds_what_follows_it_until_it_is_restored() {
    let file = emf(
        [0, 0, 1000, 1000],
        &[
            rec(33, &[]),
            rec(30, &[0, 0, 50, 50]),
            rec(42, &[10, 10, 90, 90]),
            rec(34, &[-1]),
            rec(43, &[10, 10, 20, 20]),
        ],
    );
    let svg = draw(&file).unwrap().svg;
    let clip = svg.find(r#"<g clip-path="url(#c1)">"#).expect(&svg);
    let close = svg[clip..].find("</g>").unwrap() + clip;
    let ellipse = svg.find("C").unwrap();
    let rect = svg.find(r#"d="M10 10L20 10"#).unwrap();
    assert!(clip < ellipse && ellipse < close && close < rect, "{svg}");
}

#[test]
fn a_bitmap_is_carried_as_a_png() {
    // StretchDIBits of a 2×1 bitmap, 24 bits, bottom row first: blue, red.
    let mut r = rec(
        81,
        &[
            0,
            0,
            0,
            0,
            5,
            5,
            0,
            0,
            2,
            1,
            80,
            40,
            120,
            8,
            0,
            0x00CC_0020,
            40,
            20,
        ],
    );
    let mut bmi = vec![0u8; 40];
    bmi[0] = 40;
    bmi[4] = 2;
    bmi[8] = 1;
    bmi[12] = 1;
    bmi[14] = 24;
    r.extend_from_slice(&bmi);
    r.extend_from_slice(&[255, 0, 0, 0, 0, 255, 0, 0]);
    let len = r.len() as u32;
    r[4..8].copy_from_slice(&len.to_le_bytes());
    let svg = draw(&emf([0, 0, 1000, 1000], &[r])).unwrap().svg;
    assert!(svg.contains(r#"<image width="2" height="1" preserveAspectRatio="none" transform="matrix(20 0 0 20 5 5)""#), "{svg}");
    assert!(svg.contains("data:image/png;base64,iVBORw0KGgo"), "{svg}");
}

#[test]
fn a_file_of_emf_plus_alone_draws_nothing() {
    let mut comment = rec(70, &[8]);
    comment.extend_from_slice(b"EMF+\x01\x40\x01\x00");
    let len = comment.len() as u32;
    comment[4..8].copy_from_slice(&len.to_le_bytes());
    assert!(draw(&emf([0, 0, 1000, 1000], &[comment])).is_none());
}

/// A WMF: Aldus' header with a box and an inch, the plain header, then
/// `records` of 16-bit words, then its end.
fn wmf(bbox: [i16; 4], inch: u16, records: &[Vec<u16>]) -> Vec<u8> {
    let mut out = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0];
    for v in bbox {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&inch.to_le_bytes());
    out.extend_from_slice(&[0; 6]);
    for w in [1u16, 9, 0x0300, 0, 0, 4, 0, 0, 0] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    for r in records.iter().chain(std::iter::once(&vec![0u16])) {
        out.extend_from_slice(&((r.len() + 2) as u32).to_le_bytes());
        for w in r {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
    out
}

#[test]
fn a_wmf_window_is_stretched_over_its_box() {
    // A box of 1,440 units, an inch; a window of 100 across, y up.
    let file = wmf(
        [0, 0, 1440, 1440],
        1440,
        &[
            vec![0x020B, 100, 0],
            vec![0x020C, (-100i16) as u16, 100],
            vec![0x02FC, 0, 0x00ff, 0, 0],
            vec![0x012D, 0],
            vec![0x041B, 50, 50, 100, 0],
        ],
    );
    assert!(is_wmf(&file) && is_metafile(&file));
    let d = draw(&file).unwrap();
    assert!((d.width - 96.0).abs() < 1e-6 && (d.height - 96.0).abs() < 1e-6);
    assert!(d.svg.contains(r#"viewBox="0 0 1440 1440""#), "{}", d.svg);
    assert!(
        d.svg
            .contains(r##"d="M0 0L720 0L720 720L0 720Z" fill="#ff0000""##),
        "{}",
        d.svg
    );
}

#[test]
fn a_wmf_text_is_read_in_its_fonts_code_page() {
    // A Turkish font, and "ğ" at 0xF0 in Windows-1254.
    let mut font = vec![0x02FB, (-12i16) as u16, 0, 0, 0, 400, 0, 0xA200, 0, 0];
    font.extend_from_slice(&[0; 16]);
    let file = wmf(
        [0, 0, 100, 100],
        96,
        &[font, vec![0x012D, 0], vec![0x0521, 1, 0x00F0, 20, 10]],
    );
    let svg = draw(&file).unwrap().svg;
    assert!(
        svg.contains(">ğ</text>") && svg.contains("translate(10 20)"),
        "{svg}"
    );
}

#[test]
fn a_gzipped_metafile_is_drawn_and_a_stranger_is_not() {
    use std::io::Write;
    let file = emf([0, 0, 1000, 1000], &[rec(43, &[0, 0, 10, 10])]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&file).unwrap();
    let gz = gz.finish().unwrap();
    assert!(draw(&gz).is_some());
    assert!(draw(b"not a metafile at all, not even close").is_none());
    assert!(draw(&[]).is_none());
}

#[test]
fn symbols_are_drawn_as_the_characters_they_stand_for() {
    // Symbol, in its own character set: 0xE9 is a large bracket's top.
    let mut font = vec![0x02FB, (-12i16) as u16, 0, 0, 0, 400, 0, 0x0200, 0, 0];
    font.extend_from_slice(&[0x7953, 0x626D, 0x6C6F]);
    font.extend_from_slice(&[0; 13]);
    let file = wmf(
        [0, 0, 100, 100],
        96,
        &[font, vec![0x012D, 0], vec![0x0521, 1, 0x00E9, 20, 10]],
    );
    let svg = draw(&file).unwrap().svg;
    assert!(svg.contains(">\u{23A1}</text>"), "{svg}");
    assert!(!svg.contains("'Symbol'"), "{svg}");
}

#[test]
fn a_palette_names_a_colour_by_its_place() {
    // Red and yellow; a brush of the second, by its place.
    let file = wmf(
        [0, 0, 100, 100],
        96,
        &[
            vec![0x00F7, 0x0300, 2, 0x00FF, 0, 0xFFFF, 0],
            vec![0x0234, 0],
            vec![0x02FC, 0, 0x0001, 0x0100, 0],
            vec![0x012D, 1],
            vec![0x041B, 50, 50, 10, 10],
        ],
    );
    let svg = draw(&file).unwrap().svg;
    assert!(svg.contains(r##"fill="#ffff00""##), "{svg}");
}

#[test]
fn an_old_bitmap_of_the_device_is_drawn() {
    // BitBlt of a one-bit bitmap, eight by two, with no DIB header.
    let file = wmf(
        [0, 0, 100, 100],
        96,
        &[vec![
            0x0922, 0x0020, 0x00CC, 0, 0, 2, 8, 5, 5, 0, 8, 2, 2, 0x0101, 0x00F0, 0x000F,
        ]],
    );
    let svg = draw(&file).expect("drawn").svg;
    assert!(
        svg.contains("<image") && svg.contains("data:image/png;base64,"),
        "{svg}"
    );
}

/// `ExtTextOutW` of `text` at `at`, with `dx` its spacing when there is one.
fn ext_text(at: (i32, i32), text: &str, dx: &[i32]) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let words = units.len().div_ceil(2);
    let off_dx = if dx.is_empty() {
        0
    } else {
        76 + words as i32 * 4
    };
    let mut t = vec![
        0,
        0,
        0,
        0,
        1,
        0,
        0,
        at.0,
        at.1,
        units.len() as i32,
        76,
        0,
        0,
        0,
        0,
        0,
        off_dx,
    ];
    for pair in units.chunks(2) {
        t.push(i32::from(pair[0]) | (i32::from(pair.get(1).copied().unwrap_or(0)) << 16));
    }
    t.extend_from_slice(dx);
    rec(84, &t)
}

#[test]
fn a_line_of_text_alone_at_the_edge_of_its_frame_is_drawn() {
    let d = draw(&emf([0, 0, 1000, 1000], &[ext_text((0, 0), "Hi", &[])])).expect("drawn");
    assert!(d.svg.contains(">Hi</text>"), "{}", d.svg);
}

#[test]
fn arabic_is_shaped_whole_and_kept_to_the_width_measured() {
    let d = draw(&emf(
        [0, 0, 1000, 1000],
        &[ext_text((10, 50), "سلام", &[10, 10, 10, 10])],
    ))
    .unwrap();
    assert!(
        d.svg
            .contains(r#"textLength="40" lengthAdjust="spacingAndGlyphs">سلام</text>"#),
        "{}",
        d.svg
    );
    assert!(!d.svg.contains(" x=\""), "{}", d.svg);
}

#[test]
fn a_mask_and_its_picture_leave_the_page_where_they_are_neutral() {
    assert_eq!(dib::rop_key(0x0088_00C6), Some([255, 255, 255]));
    assert_eq!(dib::rop_key(0x00EE_0086), Some([0, 0, 0]));
    assert_eq!(dib::rop_key(0x00CC_0020), None);
}
