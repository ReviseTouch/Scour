//! Drawings written by hand, a thing or two in each.

use super::*;

/// A drawing of `entities`, with `tables` before them.
fn file(tables: &str, entities: &str) -> String {
    let lines = |s: &str| -> String {
        s.split_whitespace()
            .map(|w| w.replace('_', " ") + "\r\n")
            .collect()
    };
    format!(
        "999\r\nmade by hand\r\n  0\r\nSECTION\r\n  2\r\nTABLES\r\n{}  0\r\nENDSEC\r\n  0\r\nSECTION\r\n  2\r\nENTITIES\r\n{}  0\r\nENDSEC\r\n  0\r\nEOF\r\n",
        lines(tables),
        lines(entities)
    )
}

fn svg(tables: &str, entities: &str) -> String {
    dxf(file(tables, entities).as_bytes()).unwrap().svg
}

#[test]
fn a_drawing_is_told_by_its_first_pair() {
    assert!(is_dxf(file("", "").as_bytes()));
    assert!(is_dxf(b"AutoCAD Binary DXF\r\n\x1a\0\0\0SECTION\0"));
    assert!(!is_dxf(b"0\nzero\n") && !is_dxf(b"") && !is_dxf(b"999\nonly a comment\n"));
}

#[test]
fn lines_fill_the_page_with_up_above() {
    // A line up and to the right, 100 by 50.
    let d = dxf(file("", "0 LINE 8 0 10 0 20 0 11 100 21 50").as_bytes()).unwrap();
    assert!((d.width - 1664.0).abs() < 0.1 && (d.height - 864.0).abs() < 0.1);
    assert!(d.svg.contains("M32 832L1632 32"), "{}", d.svg);
}

#[test]
fn a_layer_gives_its_colour_and_hides_what_is_on_it() {
    let layers = "0 LAYER 2 Duvar 70 0 62 1 0 LAYER 2 Kapalı 70 0 62 -3 0 LAYER 2 Donmuş 70 1 62 3";
    let s = svg(
        layers,
        "0 LINE 8 duvar 10 0 20 0 11 9 21 0 \
         0 LINE 8 Duvar 62 5 10 0 20 1 11 9 21 1 \
         0 CIRCLE 8 Kapalı 10 500 20 0 40 1 \
         0 CIRCLE 8 Donmuş 10 0 20 900 40 1",
    );
    assert!(
        s.contains("stroke=\"#ff0000\"") && s.contains("stroke=\"#0000ff\""),
        "{s}"
    );
    assert_eq!(s.matches("<path").count(), 2, "{s}");
}

#[test]
fn a_block_is_drawn_where_it_is_put() {
    let block = "0 ENDSEC 0 SECTION 2 BLOCKS 0 BLOCK 2 kare 10 1 20 1 \
                 0 LINE 8 0 10 1 20 1 11 2 21 1 0 ENDBLK";
    // Turned a quarter, ten times as large, in green: from (50, 0) upward.
    let mut plan_of = Vec::new();
    let text = file(
        block,
        "0 INSERT 8 0 62 3 2 Kare 10 50 20 0 41 10 42 10 50 90 0 LINE 8 0 62 5 10 0 20 0 11 100 21 0",
    );
    let d = dxf(text.as_bytes()).unwrap();
    plan_of.push(d.svg);
    // 100 wide is 1600: (50, 0) is 832 along; ten up is 160.
    assert!(plan_of[0].contains("M832 192L832 32"), "{}", plan_of[0]);
    // A block that holds itself ends.
    let own = "0 ENDSEC 0 SECTION 2 BLOCKS 0 BLOCK 2 A 0 LINE 8 0 10 0 20 0 11 1 21 1 0 INSERT 2 A 41 0.5 42 0.5 0 ENDBLK";
    assert!(dxf(file(own, "0 INSERT 2 A").as_bytes()).is_some());
}

#[test]
fn bulges_arcs_and_curves_pass_where_they_should() {
    // Half a turn from (0, 0) to (2, 0), bulging down.
    let p = shapes::bulged(&[((0.0, 0.0), 1.0), ((2.0, 0.0), 0.0)], false);
    let low = p.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    assert!((low + 1.0).abs() < 1e-9, "{low}");
    // From 350 degrees on to 10 goes the short way.
    let a = shapes::arc(
        (0.0, 0.0),
        (1.0, 0.0),
        (0.0, 1.0),
        350f64.to_radians(),
        10f64.to_radians(),
    );
    assert!(a.iter().all(|p| p.0 > 0.98));
    // A curve begins and ends at its frame's ends, inside the frame.
    let frame = [(0.0, 0.0), (0.0, 2.0), (2.0, 2.0), (2.0, 0.0)];
    let c = shapes::curve(&frame, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], &[], 3).unwrap();
    assert_eq!((c[0], c[c.len() - 1]), ((0.0, 0.0), (2.0, 0.0)));
    assert!((c[c.len() / 2].1 - 1.5).abs() < 1e-9);
}

#[test]
fn a_hatch_fills_its_outline_and_leaves_its_hole() {
    let s = svg(
        "",
        "0 HATCH 8 0 62 1 2 SOLID 70 1 71 0 91 2 \
         92 3 72 0 73 1 93 4 10 0 20 0 10 9 20 0 10 9 20 9 10 0 20 9 97 0 \
         92 1 93 3 72 1 10 3 20 3 11 6 21 3 72 1 10 6 20 3 11 6 21 6 72 1 10 6 20 6 11 3 21 3 97 0 \
         75 0 76 1 98 1 10 1 20 1",
    );
    assert_eq!(
        s.matches("fill-rule").count(),
        1,
        "one shape, its hole in it: {s}"
    );
    assert_eq!(s.matches('Z').count(), 2, "{s}");
}

#[test]
fn text_stands_where_it_is_set() {
    let s = svg(
        "",
        "0 LINE 8 0 10 0 20 0 11 100 21 100 \
         0 TEXT 8 0 10 0 20 0 11 50 21 50 40 5 72 1 73 2 1 SALON_%%c20 \
         0 MTEXT 8 0 10 10 20 90 40 4 71 1 1 {\\fArial;Kat}\\P2",
    );
    assert!(
        s.contains("text-anchor=\"middle\"") && s.contains(">SALON ⌀20</text>"),
        "{s}"
    );
    assert!(s.contains(">Kat</text>") && s.contains(">2</text>"), "{s}");
}

#[test]
fn a_few_strays_do_not_make_the_rest_a_dot() {
    let mut e = String::new();
    for n in 0..200 {
        e += &format!("0 LINE 8 0 10 {n} 20 0 11 {n} 21 100 ");
    }
    let d = dxf(file("", &(e + "0 POINT 8 0 10 9000000 20 4000000")).as_bytes()).unwrap();
    assert!(d.svg.matches('L').count() >= 200);
    assert!(d.width / d.height < 3.0, "{} by {}", d.width, d.height);
}

#[test]
fn the_form_in_bytes_reads_as_the_other() {
    let mut b = BINARY.to_vec();
    let text = |b: &mut Vec<u8>, code: u16, s: &str| {
        b.extend(code.to_le_bytes());
        b.extend(s.as_bytes());
        b.push(0);
    };
    text(&mut b, 0, "SECTION");
    text(&mut b, 2, "ENTITIES");
    text(&mut b, 0, "LINE");
    for (code, v) in [(10u16, 0.0f64), (20, 0.0), (11, 100.0), (21, 50.0)] {
        b.extend(code.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    text(&mut b, 0, "ENDSEC");
    assert!(dxf(&b).unwrap().svg.contains("M32 832L1632 32"));
}

#[test]
fn a_page_of_its_own_and_broken_lines_are_read() {
    let mut b = file("", "0 TEXT 8 0 10 0 20 0 40 5").into_bytes();
    let at = b.len() - "  0\r\nENDSEC\r\n  0\r\nEOF\r\n".len();
    let head = b"  9\r\n$DWGCODEPAGE\r\n  3\r\nANSI_1254\r\n";
    b.splice(at..at, *b"1\r\n\xdeantiye\r\n");
    b.splice(0..0, *head);
    assert!(dxf(&b).unwrap().svg.contains("Şantiye"));
}
