use super::*;

/// A TIFF of `pages`, each `w` × `h` and one colour, written as a scanner
/// would: one directory a page.
fn tiff_of(path: &Path, pages: &[[u8; 3]], w: u32, h: u32) {
    use tiff::encoder::{TiffEncoder, colortype};
    let f = std::fs::File::create(path).unwrap();
    let mut enc = TiffEncoder::new(f).unwrap();
    for c in pages {
        let data: Vec<u8> = (0..w * h).flat_map(|_| *c).collect();
        enc.write_image::<colortype::RGB8>(w, h, &data).unwrap();
    }
}

#[test]
fn a_tiff_of_several_pages_is_paged_and_each_page_is_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let many = dir.path().join("fax.tif");
    tiff_of(&many, &[[255, 0, 0], [0, 0, 255], [0, 255, 0]], 200, 100);
    let one = dir.path().join("photo.TIFF");
    tiff_of(&one, &[[9, 9, 9]], 40, 40);

    assert!(is_tiff(&many) && is_tiff(&one) && !is_tiff(Path::new("a.png")));
    assert!(tiff_is_paged(&many));
    // One page stays a picture.
    assert!(!tiff_is_paged(&one));
    assert!(!tiff_is_paged(&dir.path().join("missing.tif")));

    let info = tiff_info(&many).unwrap();
    assert_eq!(info.pages, 3);
    assert!((info.aspect - 0.5).abs() < 0.01);

    // Page 2, half as wide as it is: blue, scaled.
    let page = tiff_page(&many, 2, 100).unwrap();
    assert_eq!((page.width, page.height), (100, 50));
    assert_eq!(&page.rgba[..4], &[0, 0, 255, 255]);
    // Never drawn wider than it is.
    assert_eq!(tiff_page(&many, 3, 900).unwrap().width, 200);
    assert!(tiff_page(&many, 4, 100).is_none());
}

#[test]
fn a_plugins_svg_pages_are_counted_drawn_and_made_png() {
    let dir = tempfile::tempdir().unwrap();
    let page = |fill: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="297mm" viewBox="0 0 210 297"><rect width="210" height="297" fill="{fill}"/></svg>"#
        )
    };
    std::fs::write(svg_page_path(dir.path(), 1), page("#ffffff")).unwrap();
    std::fs::write(svg_page_path(dir.path(), 2), page("#00ff00")).unwrap();
    // Past a gap the pages stop.
    std::fs::write(svg_page_path(dir.path(), 4), page("#000000")).unwrap();

    let info = svg_info(dir.path()).unwrap();
    assert_eq!(info.pages, 2);
    assert!((info.aspect - 297.0 / 210.0).abs() < 0.01);
    let drawn = svg_page(dir.path(), 2, 420).unwrap();
    assert_eq!(drawn.width, 420);
    assert_eq!(drawn.height, 594);
    assert_eq!(&drawn.rgba[..4], &[0, 255, 0, 255]);

    let png = png(&drawn).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(svg_info(&dir.path().join("none")).is_none());
}
