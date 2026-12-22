use super::*;
use std::io::Write as _;

fn file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.path().join(name);
    std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
    p
}

fn encoded(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// A 6 by 4 picture, red on the left half and blue on the right.
fn halves() -> DynamicImage {
    let img = image::RgbaImage::from_fn(6, 4, |x, _| {
        if x < 3 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        }
    });
    DynamicImage::ImageRgba8(img)
}

fn pixel(p: &PageImage, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * p.width + x) * 4) as usize;
    p.rgba[at..at + 4].try_into().unwrap()
}

/// A ZIP whose entries are stored as they are.
fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let crc = |data: &[u8]| {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xedb8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    };
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let at = out.len() as u32;
        let (n, size, sum) = (name.len() as u16, data.len() as u32, crc(data));
        out.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0");
        out.extend_from_slice(&sum.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0");
        central.extend_from_slice(&sum.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&n.to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&at.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (cd_at, cd_len) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    let count = entries.len() as u16;
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn the_image_crates_formats_are_drawn_and_a_text_by_their_name_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let img = halves();
    for (name, format, src) in [
        ("a.tga", ImageFormat::Tga, img.clone()),
        ("a.qoi", ImageFormat::Qoi, img.clone()),
        ("a.ppm", ImageFormat::Pnm, img.clone()),
        (
            "a.ff",
            ImageFormat::Farbfeld,
            DynamicImage::ImageRgba16(img.to_rgba16()),
        ),
    ] {
        let p = file(&dir, name, &encoded(&src, format));
        assert!(draws_this(&p), "{name}");
        let got = draw(&p, 512).unwrap_or_else(|| panic!("{name}"));
        assert_eq!((got.width, got.height), (6, 4), "{name}");
        assert_eq!(pixel(&got, 0, 0)[..3], [255, 0, 0], "{name}");
        assert_eq!(pixel(&got, 5, 3)[..3], [0, 0, 255], "{name}");
    }
    // A LibreOffice component file and an ENVI header: text, as before.
    let dds = file(
        &dir,
        "x.component.dds",
        b"<?xml version=\"1.0\"?>\n<component/>\n",
    );
    let hdr = file(&dir, "scan.hdr", b"ENVI\ndescription = {x}\nsamples = 4\n");
    let ff = file(&dir, "plain.ff", b"not farbfeld text\n");
    for p in [&dds, &hdr, &ff] {
        assert!(draws(p) && !draws_this(p));
        assert!(draw(p, 512).is_none());
    }
}

#[test]
fn jpeg_xl_heif_and_photoshop_are_drawn_natively() {
    let dir = tempfile::tempdir().unwrap();
    // Minimal valid JXL codestream.
    let jxl = file(
        &dir,
        "photo.jxl",
        &[
            0xff, 0x0a, 0x30, 0x54, 0x10, 0x09, 0x08, 0x06, 0x01, 0x00, 0x78, 0x00, 0x4b, 0x38,
            0x41, 0x3c, 0xb6, 0x3a, 0x51, 0xfe, 0x00, 0x47, 0x1e, 0xa0, 0x85, 0xb8, 0x27, 0x1a,
            0x48, 0x45, 0x84, 0x1b, 0x71, 0x4f, 0xa8, 0x3e, 0x8e, 0x30, 0x03, 0x92, 0x84, 0x01,
        ],
    );
    assert!(draws_this(&jxl));
    let got = draw(&jxl, 512).expect("jxl");
    assert!(got.width > 0 && got.height > 0);
    let bad_jxl = file(&dir, "not.jxl", b"plain text");
    assert!(!draws_this(&bad_jxl));

    // Minimal uncompressed 2x1 HEIF (red, blue) in `heic` and `avif` containers.
    let heic_bytes = tiny_heif(b"mif1\0\0\0\0mif1heic");
    let heic = file(&dir, "shot.heic", &heic_bytes);
    assert!(draws_this(&heic));
    assert!(!sent_whole(&heic));
    let got = draw(&heic, 64).expect("heic");
    assert_eq!((got.width, got.height), (2, 1));
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&got, 1, 0), [0, 0, 255, 255]);

    let avif = file(&dir, "shot.avif", &tiny_heif(b"avif\0\0\0\0mif1avif"));
    assert!(draws_this(&avif));
    assert!(sent_whole(&avif));
    let got = draw(&avif, 64).expect("avif");
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255]);

    let mp4_as_heic = file(&dir, "fake.heic", b"\0\0\0\x14ftypisom\0\0\x02\0isom");
    assert!(!draws_this(&mp4_as_heic));

    // Minimal 2x1 uncompressed 8-bit RGB PSD (red, blue).
    let mut psd_bytes = b"8BPS\x00\x01\0\0\0\0\0\0\x00\x03".to_vec();
    psd_bytes.extend_from_slice(&1u32.to_be_bytes());
    psd_bytes.extend_from_slice(&2u32.to_be_bytes());
    psd_bytes.extend_from_slice(&8u16.to_be_bytes());
    psd_bytes.extend_from_slice(&3u16.to_be_bytes());
    psd_bytes.extend_from_slice(&[0; 12]); // empty colour, resources, layers
    psd_bytes.extend_from_slice(&0u16.to_be_bytes()); // raw compression
    psd_bytes.extend_from_slice(&[255, 0, 0, 0, 0, 255]); // R, G, B planes
    let psd = file(&dir, "art.psd", &psd_bytes);
    assert!(draws_this(&psd));
    let got = draw(&psd, 64).expect("psd");
    assert_eq!((got.width, got.height), (2, 1));
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&got, 1, 0), [0, 0, 255, 255]);

    // Gzipped SVG (`.svgz`), single-page TIFF, CBZ comic cover, and text `.key`/`.rle` safety.
    let mut gz_svg = Vec::new();
    {
        use flate2::{Compression, write::GzEncoder};
        let mut enc = GzEncoder::new(&mut gz_svg, Compression::fast());
        enc.write_all(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="#00ff00"/></svg>"##,
        )
        .unwrap();
        enc.finish().unwrap();
    }
    let svgz = file(&dir, "icon.svgz", &gz_svg);
    assert!(draws_this(&svgz));
    let got = draw(&svgz, 64).expect("svgz");
    assert_eq!((got.width, got.height), (64, 32));
    assert_eq!(pixel(&got, 10, 10), [0, 255, 0, 255]);

    let tif = file(&dir, "single.tif", &palette_tiff());
    assert!(draws_this(&tif));
    assert_eq!(draw(&tif, 64).map(|p| (p.width, p.height)), Some((2, 1)));

    let png = encoded(&halves(), ImageFormat::Png);
    let cbz = file(
        &dir,
        "issue1.cbz",
        &stored_zip(&[
            ("__MACOSX/._00.png", b"not an image"),
            (
                "pages/02.png",
                &encoded(
                    &DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                        2,
                        2,
                        image::Rgb([0, 255, 0]),
                    )),
                    ImageFormat::Png,
                ),
            ),
            ("pages/01.png", &png),
        ]),
    );
    assert!(draws_this(&cbz));
    let got = draw(&cbz, 64).expect("cbz");
    assert_eq!((got.width, got.height), (6, 4), "first sorted page wins");

    let pem_key = file(
        &dir,
        "id_ed25519.key",
        b"-----BEGIN PRIVATE KEY-----\nabc\n",
    );
    let life_rle = file(&dir, "glider.rle", b"x = 3, y = 3\nbo$2bo$3o!\n");
    assert!(draws(&pem_key) && !draws_this(&pem_key));
    assert!(draws(&life_rle) && !draws_this(&life_rle));
}

/// Minimal 2x1 RGB8 uncompressed HEIF (`unci` in `idat`) with the given `ftyp` body.
fn tiny_heif(ftyp: &[u8]) -> Vec<u8> {
    let bx = |kind: &[u8; 4], body: &[u8]| -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    };
    let full = |kind: &[u8; 4], ver: u8, body: &[u8]| -> Vec<u8> {
        let mut out = (u32::from(ver) << 24).to_be_bytes().to_vec();
        out.extend_from_slice(body);
        bx(kind, &out)
    };
    // 2x1 RGB8 pixels: red then blue.
    let pixels = [255u8, 0, 0, 0, 0, 255];
    let mut iloc = vec![0x44, 0x00, 0, 1, 0, 1, 0, 1, 0, 0, 0, 1];
    iloc.extend_from_slice(&0u32.to_be_bytes());
    iloc.extend_from_slice(&(pixels.len() as u32).to_be_bytes());
    let ispe = full(b"ispe", 0, &[0, 0, 0, 2, 0, 0, 0, 1]);
    let cmpd = bx(b"cmpd", &[0, 0, 0, 3, 0, 4, 0, 5, 0, 6]); // R, G, B
    let mut uncc = vec![0; 4];
    uncc.extend_from_slice(&3u32.to_be_bytes());
    for i in 0..3u16 {
        uncc.extend_from_slice(&i.to_be_bytes());
        uncc.extend_from_slice(&[7, 0, 0]);
    }
    uncc.extend_from_slice(&[0, 1, 0, 0]); // 4:4:4, pixel-interleaved
    uncc.extend_from_slice(&[0; 20]); // pixel/row/tile align, 1x1 tiles
    let mut ipco = ispe;
    ipco.extend(cmpd);
    ipco.extend(full(b"uncC", 0, &uncc));
    let ipma = full(b"ipma", 0, &[0, 0, 0, 1, 0, 1, 3, 1, 2, 3]);
    let mut hdlr = vec![0; 4];
    hdlr.extend_from_slice(b"pict");
    hdlr.extend_from_slice(&[0; 13]);
    let mut iinf = vec![0, 1];
    iinf.extend(full(b"infe", 2, &[0, 1, 0, 0, b'u', b'n', b'c', b'i', 0]));
    let mut meta = full(b"hdlr", 0, &hdlr);
    meta.extend(full(b"pitm", 0, &[0, 1]));
    meta.extend(full(b"iloc", 1, &iloc));
    meta.extend(full(b"iinf", 0, &iinf));
    meta.extend(bx(b"iprp", &[bx(b"ipco", &ipco), ipma].concat()));
    meta.extend(bx(b"idat", &pixels));
    let mut out = bx(b"ftyp", ftyp);
    out.extend(full(b"meta", 0, &meta));
    out
}

#[test]
fn light_is_tone_mapped_not_clipped() {
    let dir = tempfile::tempdir().unwrap();
    // Linear light far above 1: a plain conversion would be white.
    let bright =
        image::Rgb32FImage::from_fn(8, 8, |x, _| image::Rgb([40.0 + x as f32 * 10.0, 20.0, 5.0]));
    let p = file(
        &dir,
        "sky.exr",
        &encoded(&DynamicImage::ImageRgb32F(bright), ImageFormat::OpenExr),
    );
    assert!(draws_this(&p));
    let got = draw(&p, 512).unwrap();
    let [r, g, b, _] = pixel(&got, 4, 4);
    assert!(r < 250 && r > g && g > b, "{r} {g} {b}");
}

#[test]
fn a_pixmap_and_a_bitmap_are_drawn_from_their_source() {
    let dir = tempfile::tempdir().unwrap();
    let xpm = file(
        &dir,
        "i.xpm",
        b"/* XPM */\nstatic char *i[] = {\n/* w h n cpp */\n\"3 2 3 1\",\n\". c None\",\n\"# c #FF0000\",\n\"o c white\",\n\"#.o\",\n\"o#.\"};\n",
    );
    assert!(draws_this(&xpm));
    let got = draw(&xpm, 64).unwrap();
    assert_eq!((got.width, got.height), (3, 2));
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&got, 1, 0)[3], 0, "None is clear");
    assert_eq!(pixel(&got, 2, 0), [255, 255, 255, 255]);
    let xbm = file(
        &dir,
        "b.xbm",
        b"#define b_width 10\n#define b_height 2\nstatic unsigned char b_bits[] = {\n 0x01, 0x02, 0xff, 0x03 };\n",
    );
    assert!(draws_this(&xbm));
    let got = draw(&xbm, 64).unwrap();
    assert_eq!((got.width, got.height), (10, 2));
    assert_eq!(pixel(&got, 0, 0)[..3], [0, 0, 0], "bit 0 of 0x01");
    assert_eq!(pixel(&got, 1, 0)[..3], [255, 255, 255]);
    assert_eq!(pixel(&got, 9, 0)[..3], [0, 0, 0], "bit 1 of 0x02");
    assert_eq!(pixel(&got, 9, 1)[..3], [0, 0, 0], "bit 1 of 0x03");
}

#[test]
fn cursors_a_dib_and_apples_icons() {
    let dir = tempfile::tempdir().unwrap();
    let img = halves();
    let mut ico = encoded(&img, ImageFormat::Ico);
    ico[2] = 2;
    let cur = file(&dir, "a.cur", &ico);
    assert!(draws_this(&cur));
    assert_eq!(draw(&cur, 64).map(|p| (p.width, p.height)), Some((6, 4)));

    let mut ani = b"RIFF\0\0\0\0ACON".to_vec();
    ani.extend_from_slice(b"anih\x04\0\0\0\0\0\0\0");
    let mut fram = b"fram".to_vec();
    fram.extend_from_slice(b"icon");
    fram.extend_from_slice(&(ico.len() as u32).to_le_bytes());
    fram.extend_from_slice(&ico);
    ani.extend_from_slice(b"LIST");
    ani.extend_from_slice(&(fram.len() as u32).to_le_bytes());
    ani.extend_from_slice(&fram);
    let ani = file(&dir, "a.ani", &ani);
    assert!(draws_this(&ani));
    assert_eq!(draw(&ani, 64).map(|p| (p.width, p.height)), Some((6, 4)));

    let bmp = encoded(&DynamicImage::ImageRgb8(img.to_rgb8()), ImageFormat::Bmp);
    let dib = file(&dir, "a.dib", &bmp[14..]);
    assert!(draws_this(&dib));
    let got = draw(&dib, 64).unwrap();
    assert_eq!(pixel(&got, 0, 0)[..3], [255, 0, 0]);
    // Most `.dib` files are whole BMPs.
    let whole = file(&dir, "b.dib", &bmp);
    assert!(draws_this(&whole));
    assert_eq!(draw(&whole, 64).map(|p| (p.width, p.height)), Some((6, 4)));

    let png = encoded(&img, ImageFormat::Png);
    let mut icns = b"icns".to_vec();
    icns.extend_from_slice(&((8 + 8 + png.len()) as u32).to_be_bytes());
    icns.extend_from_slice(b"ic08");
    icns.extend_from_slice(&((8 + png.len()) as u32).to_be_bytes());
    icns.extend_from_slice(&png);
    let icns = file(&dir, "a.icns", &icns);
    assert!(draws_this(&icns));
    assert_eq!(draw(&icns, 64).map(|p| (p.width, p.height)), Some((6, 4)));
}

#[test]
fn an_old_icon_is_run_length_coded_by_channel() {
    // 16 by 16, 256 pixels a channel: red 255 and green 0 in two repeats
    // (130 and 126), blue 128 literal sevens and then 128 nines repeated.
    let mut data = vec![255, 255, 251, 255, 255, 0, 251, 0, 0x7f];
    data.extend(std::iter::repeat_n(7u8, 128));
    data.extend_from_slice(&[253, 9]);
    let img = icons::old_icon_for_tests(&data, None, 16)
        .unwrap()
        .into_rgba8();
    assert_eq!(img.get_pixel(0, 0).0, [255, 0, 7, 255]);
    assert_eq!(img.get_pixel(15, 15).0, [255, 0, 9, 255]);
}

#[test]
fn a_document_shows_the_picture_its_program_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let png = encoded(&halves(), ImageFormat::Png);
    let kra = file(
        &dir,
        "art.kra",
        &stored_zip(&[
            ("mimetype", b"application/x-krita"),
            ("mergedimage.png", &png),
        ]),
    );
    assert!(draws_this(&kra));
    assert_eq!(draw(&kra, 64).map(|p| (p.width, p.height)), Some((6, 4)));
    let jpeg = encoded(
        &DynamicImage::ImageRgb8(halves().to_rgb8()),
        ImageFormat::Jpeg,
    );
    let pages = file(
        &dir,
        "letter.pages",
        &stored_zip(&[("Index/Document.iwa", b"x"), ("preview.jpg", &jpeg)]),
    );
    assert_eq!(draw(&pages, 64).map(|p| (p.width, p.height)), Some((6, 4)));
    // A ZIP with none of the names: nothing, not some other picture.
    let bare = file(&dir, "plain.sketch", &stored_zip(&[("other.png", &png)]));
    assert!(draw(&bare, 64).is_none());

    let mut affinity = vec![0x00, 0xff, b'K', b'A', 0, 0, 0, 0];
    affinity.extend_from_slice(&[7; 100]);
    affinity.extend_from_slice(&png);
    affinity.extend_from_slice(&[9; 50]);
    let af = file(&dir, "logo.afdesign", &affinity);
    assert!(draws_this(&af));
    assert_eq!(draw(&af, 64).map(|p| (p.width, p.height)), Some((6, 4)));
}

#[test]
fn blenders_thumbnail_is_its_test_block_bottom_row_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = b"BLENDER-v300".to_vec();
    let block = |code: &[u8], data: &[u8], b: &mut Vec<u8>| {
        b.extend_from_slice(code);
        b.extend_from_slice(&(data.len() as i32).to_le_bytes());
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(data);
    };
    block(b"REND", &[1; 40], &mut b);
    let mut test = Vec::new();
    test.extend_from_slice(&2i32.to_le_bytes());
    test.extend_from_slice(&2i32.to_le_bytes());
    // Bottom row green, top row red.
    test.extend_from_slice(&[0, 255, 0, 255, 0, 255, 0, 255]);
    test.extend_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255]);
    block(b"TEST", &test, &mut b);
    block(b"ENDB", &[], &mut b);
    let p = file(&dir, "scene.blend", &b);
    assert!(draws_this(&p));
    let got = draw(&p, 64).unwrap();
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255], "the top row");
    assert_eq!(pixel(&got, 1, 1), [0, 255, 0, 255]);
}

#[test]
fn illustrators_pdf_is_its_pages_and_its_xmp_its_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut ai = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n<x:xmpmeta><xmpGImg:image>".to_vec();
    ai.extend_from_slice(xmp_thumbnail().as_bytes());
    ai.extend_from_slice(b"</xmpGImg:image></x:xmpmeta>");
    let p = file(&dir, "logo.ai", &ai);
    assert!(crate::doc::pdf_by_another_name(&p));
    assert!(draws_this(&p));
    assert_eq!(draw(&p, 64).map(|i| (i.width, i.height)), Some((6, 4)));
    // The same bytes by a PDF's own name are a PDF, not another name's; and
    // an Illustrator 8 file is PostScript, with no preview here to draw.
    assert!(!crate::doc::pdf_by_another_name(&file(
        &dir, "logo.pdf", &ai
    )));
    let ps = file(
        &dir,
        "old.ai",
        b"%!PS-Adobe-3.0\n%%Creator: Adobe Illustrator(R) 8.0\n",
    );
    assert!(!crate::doc::pdf_by_another_name(&ps));
    assert!(!draws_this(&ps));
}

#[test]
fn an_eps_preview_in_hexadecimal_inks_its_ones() {
    let dir = tempfile::tempdir().unwrap();
    let eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 8 2\n%%BeginPreview: 8 2 1 2\n%F0\n%0F\n%%EndPreview\nshowpage\n";
    let p = file(&dir, "a.eps", eps);
    assert!(draws_this(&p));
    let got = draw(&p, 64).unwrap();
    assert_eq!(pixel(&got, 0, 0)[..3], [0, 0, 0]);
    assert_eq!(pixel(&got, 7, 0)[..3], [255, 255, 255]);
    assert_eq!(pixel(&got, 7, 1)[..3], [0, 0, 0]);
    // PostScript with no preview stays the text it is.
    let plain = file(&dir, "b.eps", b"%!PS-Adobe-3.0 EPSF-3.0\nnewpath\n");
    assert!(!draws_this(&plain));
}

/// A TIFF-shaped raw file: its first directory names a JPEG and says the
/// camera was turned; a second, smaller JPEG under it is the thumbnail.
fn raw_file(big: &[u8], small: &[u8]) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes());
        b.extend_from_slice(&value.to_le_bytes());
    };
    let ifd0_len = 2 + 3 * 12 + 4;
    let ifd1 = 8 + ifd0_len;
    let ifd1_len = 2 + 2 * 12 + 4;
    let big_at = (ifd1 + ifd1_len) as u32;
    let small_at = big_at + big.len() as u32;
    b.extend_from_slice(&3u16.to_le_bytes());
    entry(&mut b, 0x0112, 3, 1, 6);
    entry(&mut b, 0x0201, 4, 1, big_at);
    entry(&mut b, 0x0202, 4, 1, big.len() as u32);
    b.extend_from_slice(&(ifd1 as u32).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    entry(&mut b, 0x0201, 4, 1, small_at);
    entry(&mut b, 0x0202, 4, 1, small.len() as u32);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(big);
    b.extend_from_slice(small);
    b
}

#[test]
fn a_raw_file_shows_the_cameras_picture_the_smallest_that_fills() {
    let dir = tempfile::tempdir().unwrap();
    let jpeg = |w, h| {
        encoded(
            &DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]))),
            ImageFormat::Jpeg,
        )
    };
    let (big, small) = (jpeg(400, 300), jpeg(160, 120));
    assert_eq!(raw::decodable_for_tests(&big), Some((400, 300)));
    let p = file(&dir, "shot.nef", &raw_file(&big, &small));
    assert!(draws_this(&p));
    // Turned: the camera was held upright.
    assert_eq!(
        draw(&p, 1000).map(|i| (i.width, i.height)),
        Some((300, 400))
    );
    assert_eq!(draw(&p, 100).map(|i| (i.width, i.height)), Some((75, 100)));

    // Canon's CR3 is no TIFF: its JPEGs are found by their marks.
    let mut cr3 = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
    cr3.extend_from_slice(&[0x11; 300]);
    cr3.extend_from_slice(&big);
    cr3.extend_from_slice(&[0x22; 300]);
    let p = file(&dir, "shot.cr3", &cr3);
    assert!(draws_this(&p));
    assert_eq!(
        draw(&p, 1000).map(|i| (i.width, i.height)),
        Some((400, 300))
    );

    // Fujifilm's header points at its JPEG.
    let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
    raf.resize(100, 0);
    let at = raf.len() as u32;
    raf[84..88].copy_from_slice(&at.to_be_bytes());
    raf[88..92].copy_from_slice(&(big.len() as u32).to_be_bytes());
    raf.extend_from_slice(&big);
    let p = file(&dir, "shot.raf", &raf);
    assert_eq!(
        draw(&p, 1000).map(|i| (i.width, i.height)),
        Some((400, 300))
    );

    // A phone's "raw" that is a JPEG.
    let p = file(&dir, "phone.dng", &small);
    assert!(draws_this(&p));
    assert_eq!(
        draw(&p, 1000).map(|i| (i.width, i.height)),
        Some((160, 120))
    );
}

/// A TIFF of two pixels by their palette's colours: red, then blue.
fn palette_tiff() -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes());
        b.extend_from_slice(&value.to_le_bytes());
    };
    let map_at = 8 + 2 + 10 * 12 + 4;
    let data_at = map_at + 768 * 2;
    b.extend_from_slice(&10u16.to_le_bytes());
    entry(&mut b, 256, 3, 1, 2);
    entry(&mut b, 257, 3, 1, 1);
    entry(&mut b, 258, 3, 1, 8);
    entry(&mut b, 259, 3, 1, 1);
    entry(&mut b, 262, 3, 1, 3);
    entry(&mut b, 273, 4, 1, data_at as u32);
    entry(&mut b, 277, 3, 1, 1);
    entry(&mut b, 278, 3, 1, 1);
    entry(&mut b, 279, 4, 1, 2);
    entry(&mut b, 320, 3, 768, map_at as u32);
    b.extend_from_slice(&0u32.to_le_bytes());
    let mut map = [0u16; 768];
    map[0] = 0xffff;
    map[512 + 1] = 0xffff;
    for v in map {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&[0, 1]);
    b
}

#[test]
fn a_binary_eps_shows_its_tiff_a_palettes_too() {
    let dir = tempfile::tempdir().unwrap();
    let ps = b"%!PS-Adobe-3.0 EPSF-3.0\nshowpage\n";
    let tiff = palette_tiff();
    let mut eps = vec![0xc5, 0xd0, 0xd3, 0xc6];
    for v in [30, ps.len(), 0, 0, 30 + ps.len(), tiff.len()] {
        eps.extend_from_slice(&(v as u32).to_le_bytes());
    }
    eps.extend_from_slice(&[0xff, 0xff]);
    eps.extend_from_slice(ps);
    eps.extend_from_slice(&tiff);
    let p = file(&dir, "a.eps", &eps);
    assert!(draws_this(&p));
    let got = draw(&p, 64).unwrap();
    assert_eq!((got.width, got.height), (2, 1));
    assert_eq!(pixel(&got, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&got, 1, 0), [0, 0, 255, 255]);
}

#[test]
fn a_lossless_jpeg_is_raw_data_and_never_a_candidate() {
    let mut sof3 = vec![0xff, 0xd8, 0xff, 0xc3, 0, 11, 8, 0, 4, 0, 6, 1, 1, 0x11, 0];
    sof3.extend_from_slice(&[0xff, 0xd9]);
    assert_eq!(raw::decodable_for_tests(&sof3), None);
}

/// `halves()` as a JPEG, in base64 as XMP writes it: in lines, each ended
/// by an escaped line feed.
fn xmp_thumbnail() -> String {
    let jpeg = encoded(
        &DynamicImage::ImageRgb8(halves().to_rgb8()),
        ImageFormat::Jpeg,
    );
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::new();
    for (k, chunk) in jpeg.chunks(3).enumerate() {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                b64.push(alphabet[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                b64.push('=');
            }
        }
        if k % 19 == 18 {
            b64.push_str("&#xA;");
        }
    }
    b64
}

#[test]
fn indesigns_thumbnail_is_read_from_its_xmp() {
    let dir = tempfile::tempdir().unwrap();
    let b64 = xmp_thumbnail();
    let mut indd = embedded::INDESIGN.to_vec();
    indd.extend_from_slice(&[0; 200]);
    indd.extend_from_slice(b"<xmpGImg:width>6</xmpGImg:width><xmpGImg:image>");
    indd.extend_from_slice(b64.as_bytes());
    indd.extend_from_slice(b"</xmpGImg:image>");
    let p = file(&dir, "book.indd", &indd);
    assert!(draws_this(&p));
    assert_eq!(draw(&p, 64).map(|i| (i.width, i.height)), Some((6, 4)));
}

/// A drawing with the header's pointer, the mark and the list AutoCAD
/// writes: a header of zeros first, then one picture of `kind`.
fn drawing(version: &[u8; 6], kind: u8, picture: &[u8]) -> Vec<u8> {
    let at = 0x40u32;
    let mut b = version.to_vec();
    b.resize(13, 0);
    b.extend_from_slice(&at.to_le_bytes());
    b.resize(at as usize, 0);
    b.extend_from_slice(&[
        0x1f, 0x25, 0x6d, 0x07, 0xd4, 0x36, 0x28, 0x28, 0x9d, 0x57, 0xca, 0x3f, 0x9d, 0x44, 0x10,
        0x2b,
    ]);
    let list = at + 16 + 4 + 1 + 18;
    b.extend_from_slice(&(picture.len() as u32 + 80 + 19).to_le_bytes());
    b.push(2);
    b.push(1);
    b.extend_from_slice(&list.to_le_bytes());
    b.extend_from_slice(&80u32.to_le_bytes());
    b.push(kind);
    b.extend_from_slice(&(list + 80).to_le_bytes());
    b.extend_from_slice(&(picture.len() as u32).to_le_bytes());
    b.extend_from_slice(&[0; 80]);
    b.extend_from_slice(picture);
    b.extend_from_slice(b"the drawing itself, which nothing here reads");
    b
}

#[test]
fn a_drawing_shows_the_picture_it_keeps_of_itself() {
    let dir = tempfile::tempdir().unwrap();
    // Since 2013, a PNG.
    let new = drawing(b"AC1032", 6, &encoded(&halves(), ImageFormat::Png));
    let p = file(&dir, "plan.dwg", &new);
    assert!(draws(&p) && draws_this(&p));
    let img = draw(&p, 64).expect("a picture");
    assert_eq!((img.width, img.height), (6, 4));
    assert_eq!(pixel(&img, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&img, 5, 3), [0, 0, 255, 255]);

    // Before, a bitmap without the file header a BMP starts with.
    let bmp = encoded(
        &DynamicImage::ImageRgb8(halves().to_rgb8()),
        ImageFormat::Bmp,
    );
    let old = drawing(b"AC1015", 2, &bmp[14..]);
    let p = file(&dir, "old.dwt", &old);
    let img = draw(&p, 64).expect("a picture");
    assert_eq!((img.width, img.height), (6, 4));
    assert_eq!(pixel(&img, 5, 0), [0, 0, 255, 255]);

    // A drawing saved without one, a pointer past the end, a file that only
    // has the name: nothing, and nothing read past what is there.
    let mut none = new.clone();
    none[0x40] = 0;
    assert!(draw(&file(&dir, "bare.dwg", &none), 64).is_none());
    let mut far = new.clone();
    far[13..17].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(draw(&file(&dir, "far.dwg", &far), 64).is_none());
    assert!(draw(&file(&dir, "cut.dwg", &new[..0x60]), 64).is_none());
    let p = file(&dir, "notes.dwg", b"not a drawing at all");
    assert!(draws(&p) && !draws_this(&p));
    assert!(draw(&p, 64).is_none());
}

#[test]
fn every_reader_is_a_direct_row_of_the_table() {
    for e in [
        "3fr",
        "af",
        "afdesign",
        "afphoto",
        "afpub",
        "ani",
        "arw",
        "avif",
        "blend",
        "blend1",
        "cbz",
        "cdr",
        "cr2",
        "cr3",
        "crw",
        "cur",
        "dcr",
        "dds",
        "dib",
        "dng",
        "dwg",
        "dwt",
        "emf",
        "emz",
        "eps",
        "epsf",
        "epsi",
        "erf",
        "exr",
        "fcstd",
        "ff",
        "geotiff",
        "hdr",
        "heic",
        "heics",
        "heif",
        "heifs",
        "hif",
        "icns",
        "iiq",
        "indd",
        "indt",
        "j2c",
        "j2k",
        "jp2",
        "jpc",
        "jpf",
        "jpx",
        "jxl",
        "k25",
        "kdc",
        "key",
        "kra",
        "kth",
        "mef",
        "mos",
        "mrw",
        "nef",
        "nmbtemplate",
        "nrw",
        "numbers",
        "odc",
        "odf",
        "odg",
        "odi",
        "ora",
        "orf",
        "otg",
        "oti",
        "pages",
        "pam",
        "pbm",
        "pef",
        "pgm",
        "pnm",
        "ppm",
        "procreate",
        "psb",
        "psd",
        "qoi",
        "raf",
        "rgbe",
        "rle",
        "rw2",
        "rwl",
        "sketch",
        "sr2",
        "srf",
        "srw",
        "std",
        "svgz",
        "sxd",
        "template",
        "tga",
        "tif",
        "tiff",
        "tpic",
        "vsdm",
        "vsdx",
        "vstm",
        "vstx",
        "wmf",
        "wmz",
        "x3f",
        "xbm",
        "xmind",
        "xpm",
        "xyze",
    ] {
        assert!(reader(e).is_some(), "{e}");
        assert!(scour_formats::of(e).is_some_and(|f| f.direct), "{e}");
    }
    // A name `reader` knows that the table does not mark `direct` would
    // never reach it: the two lists are one.
    for f in scour_formats::FORMATS.iter().filter(|f| f.direct) {
        let native = matches!(
            f.ext,
            "ai" | "ait"
                | "apng"
                | "bmp"
                | "gif"
                | "ico"
                | "jfi"
                | "jfif"
                | "jif"
                | "jpe"
                | "jpeg"
                | "jpg"
                | "mpo"
                | "png"
                | "svg"
                | "webp"
        );
        if matches!(f.ext, "ai" | "ait") {
            assert!(reader(f.ext).is_some(), "{}", f.ext);
        } else {
            assert_eq!(reader(f.ext).is_some(), !native, "{}", f.ext);
        }
    }
}

#[path = "../../../scour-extract/src/compound/made.rs"]
mod made;

#[test]
fn a_compound_file_is_drawn_by_the_picture_it_keeps() {
    let dir = tempfile::tempdir().unwrap();
    // Inventor's: a PNG in a stream of its own.
    let png = encoded(&halves(), ImageFormat::Png);
    let part = file(&dir, "part.ipt", &made::compound(&[("PreviewPNG", &png)]));
    // The rest: a bitmap among the properties, after the clipboard's marks.
    let mut dib = Vec::new();
    dib.extend((-1i32).to_le_bytes());
    dib.extend(8u32.to_le_bytes());
    dib.extend(&encoded(&halves(), ImageFormat::Bmp)[14..]);
    let mut kept = (dib.len() as u32).to_le_bytes().to_vec();
    kept.extend(&dib);
    let set = made::summary(17, 71, &kept);
    let drawing = file(
        &dir,
        "drawing.vsd",
        &made::compound(&[("\u{5}SummaryInformation", &set)]),
    );
    for path in [part, drawing] {
        assert!(draws_this(&path), "{path:?}");
        let p = draw(&path, 64).unwrap();
        assert_eq!((p.width, p.height), (6, 4), "{path:?}");
        assert_eq!(pixel(&p, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&p, 5, 3), [0, 0, 255, 255]);
    }
    // One that keeps none, and an ssh key by Publisher's name.
    let none = file(
        &dir,
        "none.vsd",
        &made::compound(&[("VisioDocument", b"x")]),
    );
    let key = file(
        &dir,
        "id.pub",
        b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA nobody",
    );
    assert!(!draws_this(&none) && !draws_this(&key));
}
