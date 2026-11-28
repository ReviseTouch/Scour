use std::io::Cursor;

use super::*;

/// A file as Photoshop lays one out: the header, the colour mode data, the
/// resources, an empty layer section, then the composite's `body`.
struct File {
    big: bool,
    mode: u16,
    depth: u16,
    channels: u16,
    w: u32,
    h: u32,
    colours: Vec<u8>,
    resources: Vec<u8>,
    clear: bool,
}

impl File {
    fn new(mode: u16, depth: u16, channels: u16, w: u32, h: u32) -> File {
        File {
            big: false,
            mode,
            depth,
            channels,
            w,
            h,
            colours: Vec::new(),
            resources: Vec::new(),
            clear: false,
        }
    }

    fn head(&self) -> Vec<u8> {
        let mut b = b"8BPS".to_vec();
        b.extend_from_slice(&(if self.big { 2u16 } else { 1 }).to_be_bytes());
        b.extend_from_slice(&[0; 6]);
        b.extend_from_slice(&self.channels.to_be_bytes());
        b.extend_from_slice(&self.h.to_be_bytes());
        b.extend_from_slice(&self.w.to_be_bytes());
        b.extend_from_slice(&self.depth.to_be_bytes());
        b.extend_from_slice(&self.mode.to_be_bytes());
        b.extend_from_slice(&(self.colours.len() as u32).to_be_bytes());
        b.extend_from_slice(&self.colours);
        b.extend_from_slice(&(self.resources.len() as u32).to_be_bytes());
        b.extend_from_slice(&self.resources);
        // A layer section: the layer info's length and the layer count,
        // negative when the first alpha channel is the composite's
        // transparency, then bytes nobody reads.
        let mut layers = Vec::new();
        if self.big {
            layers.extend_from_slice(&6u64.to_be_bytes());
        } else {
            layers.extend_from_slice(&6u32.to_be_bytes());
        }
        layers.extend_from_slice(&(if self.clear { -1i16 } else { 1 }).to_be_bytes());
        layers.extend_from_slice(&[0xAB; 4]);
        if self.big {
            b.extend_from_slice(&(layers.len() as u64).to_be_bytes());
        } else {
            b.extend_from_slice(&(layers.len() as u32).to_be_bytes());
        }
        b.extend_from_slice(&layers);
        b
    }

    /// Every channel's rows as they are, one after another.
    fn raw(&self, rows: &[Vec<u8>]) -> Vec<u8> {
        let mut b = self.head();
        b.extend_from_slice(&0u16.to_be_bytes());
        for r in rows {
            b.extend_from_slice(r);
        }
        b
    }

    /// The same rows in PackBits, their lengths first.
    fn packed(&self, rows: &[Vec<u8>]) -> Vec<u8> {
        let mut b = self.head();
        b.extend_from_slice(&1u16.to_be_bytes());
        let packed: Vec<Vec<u8>> = rows.iter().map(|r| pack(r)).collect();
        for p in &packed {
            if self.big {
                b.extend_from_slice(&(p.len() as u32).to_be_bytes());
            } else {
                b.extend_from_slice(&(p.len() as u16).to_be_bytes());
            }
        }
        for p in &packed {
            b.extend_from_slice(p);
        }
        b
    }
}

/// PackBits: runs of three or more as repeats, the rest as literals.
fn pack(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < row.len() {
        let mut run = 1;
        while i + run < row.len() && row[i + run] == row[i] && run < 128 {
            run += 1;
        }
        if run >= 3 {
            out.push((1 - run as i16) as i8 as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let start = i;
        while i < row.len() && i - start < 128 {
            if i + 2 < row.len() && row[i] == row[i + 1] && row[i] == row[i + 2] {
                break;
            }
            i += 1;
        }
        out.push((i - start - 1) as u8);
        out.extend_from_slice(&row[start..i]);
    }
    out
}

fn read(bytes: &[u8], side: u32) -> Result<Picture, Error> {
    composite(Cursor::new(bytes), side)
}

fn px(p: &Picture, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]
}

/// Three planes, red, green and blue, each a row per line.
fn rgb_rows(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<Vec<u8>> {
    (0..3)
        .flat_map(|c| {
            let f = &f;
            (0..h).map(move |y| (0..w).map(|x| f(x, y)[c]).collect())
        })
        .collect()
}

#[test]
fn an_rgb_composite_is_read_pixel_for_pixel() {
    let f = File::new(3, 8, 3, 3, 2);
    let colour = |x: u32, y: u32| [(x * 80) as u8, (y * 200) as u8, 7];
    let p = read(&f.raw(&rgb_rows(3, 2, colour)), 100).unwrap();
    assert_eq!((p.width, p.height), (3, 2));
    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(px(&p, x, y), colour(x, y));
        }
    }
    assert!(p.rgba.as_chunks::<4>().0.iter().all(|c| c[3] == 255));
}

/// PackBits and raw rows draw the same picture, and a fourth channel — the
/// transparency, or a saved selection — is passed over.
#[test]
fn packed_rows_read_as_raw_ones_do() {
    let (w, h) = (300, 41);
    let colour = |x: u32, y: u32| {
        [
            (x / 7) as u8,
            ((x * y) % 251) as u8,
            if x > 150 { 9 } else { 200 },
        ]
    };
    let mut rows = rgb_rows(w, h, colour);
    rows.extend((0..h).map(|_| vec![0x55; w as usize]));
    let f = File::new(3, 8, 4, w, h);
    let raw = read(&f.raw(&rows), 1000).unwrap();
    let packed = read(&f.packed(&rows), 1000).unwrap();
    assert_eq!(raw, packed);
    assert_eq!(px(&raw, 200, 3), colour(200, 3));
}

/// Scaled down, each pixel is the average of the box it stands for.
#[test]
fn a_large_picture_is_averaged_into_a_small_one() {
    let f = File::new(1, 8, 1, 8, 4);
    let rows: Vec<Vec<u8>> = (0..4)
        .map(|_| [0, 0, 0, 0, 255, 255, 255, 255].to_vec())
        .collect();
    let p = read(&f.raw(&rows), 2).unwrap();
    assert_eq!((p.width, p.height), (2, 1));
    assert_eq!(px(&p, 0, 0), [0; 3]);
    assert_eq!(px(&p, 1, 0), [255; 3]);
    // A checkerboard is grey.
    let rows: Vec<Vec<u8>> = (0..4)
        .map(|y| {
            (0..8)
                .map(|x| if (x + y) % 2 == 0 { 0 } else { 255 })
                .collect()
        })
        .collect();
    let p = read(&f.raw(&rows), 1).unwrap();
    assert_eq!((p.width, p.height), (1, 1));
    assert!((126..=129).contains(&px(&p, 0, 0)[0]));
}

/// A box far larger than four pixels is sampled, not read whole, and still
/// comes out its colour; the side asked for is kept.
#[test]
fn a_huge_box_is_sampled() {
    let (w, h) = (4000, 1000);
    let f = File::new(1, 8, 1, w, h);
    let rows: Vec<Vec<u8>> = (0..h)
        .map(|_| (0..w).map(|x| if x < 2000 { 30 } else { 220 }).collect())
        .collect();
    let p = read(&f.packed(&rows), 40).unwrap();
    assert_eq!((p.width, p.height), (40, 10));
    assert_eq!(px(&p, 5, 5), [30; 3]);
    assert_eq!(px(&p, 35, 5), [220; 3]);
}

/// A negative layer count: the fourth channel is how opaque the composite
/// is. A positive one: it is a saved selection, and the picture is opaque.
#[test]
fn the_first_alpha_is_the_transparency_when_the_layers_say_so() {
    let mut f = File::new(3, 8, 4, 2, 1);
    let rows = vec![vec![10, 20], vec![30, 40], vec![50, 60], vec![0, 255]];
    let p = read(&f.raw(&rows), 10).unwrap();
    assert_eq!((p.rgba[3], p.rgba[7]), (255, 255));
    f.clear = true;
    let p = read(&f.packed(&rows), 10).unwrap();
    assert_eq!(p.rgba, [10, 30, 50, 0, 20, 40, 60, 255]);
    // Grey and its transparency.
    let mut f = File::new(1, 8, 2, 1, 1);
    f.clear = true;
    let p = read(&f.raw(&[vec![77], vec![128]]), 10).unwrap();
    assert_eq!(p.rgba, [77, 77, 77, 128]);
}

#[test]
fn cmyk_is_stored_inverted() {
    let f = File::new(4, 8, 4, 2, 1);
    // No ink, then full cyan; black off for both.
    let rows = vec![vec![255, 0], vec![255, 255], vec![255, 255], vec![255, 255]];
    let p = read(&f.raw(&rows), 10).unwrap();
    assert_eq!(px(&p, 0, 0), [255, 255, 255]);
    assert_eq!(px(&p, 1, 0), [0, 255, 255]);
}

#[test]
fn an_indexed_picture_takes_its_palette() {
    let mut f = File::new(2, 8, 1, 2, 1);
    let mut pal = vec![0u8; 768];
    pal[3] = 10;
    pal[256 + 3] = 20;
    pal[512 + 3] = 30;
    pal[200] = 99;
    f.colours = pal;
    let p = read(&f.raw(&[vec![3, 200]]), 10).unwrap();
    assert_eq!(px(&p, 0, 0), [10, 20, 30]);
    assert_eq!(px(&p, 1, 0), [99, 0, 0]);
}

#[test]
fn a_bitmap_sets_a_bit_for_black() {
    let f = File::new(0, 1, 1, 10, 1);
    let p = read(&f.raw(&[vec![0b1010_0000, 0b0100_0000]]), 100).unwrap();
    let row: Vec<u8> = (0..10).map(|x| px(&p, x, 0)[0]).collect();
    assert_eq!(row, [0, 255, 0, 255, 255, 255, 255, 255, 255, 0]);
}

#[test]
fn sixteen_bits_are_read_by_their_high_byte() {
    let f = File::new(1, 16, 1, 2, 1);
    let p = read(&f.raw(&[vec![0x12, 0x34, 0xFE, 0xFF]]), 10).unwrap();
    assert_eq!((px(&p, 0, 0)[0], px(&p, 1, 0)[0]), (0x12, 0xFE));
}

#[test]
fn thirty_two_bits_are_linear_light() {
    let f = File::new(1, 32, 1, 3, 1);
    let mut row = Vec::new();
    for v in [0.0f32, 1.0, 0.218] {
        row.extend_from_slice(&v.to_be_bytes());
    }
    let p = read(&f.raw(&[row]), 10).unwrap();
    let got: Vec<u8> = (0..3).map(|x| px(&p, x, 0)[0]).collect();
    assert_eq!(got[..2], [0, 255]);
    assert!((125..=130).contains(&got[2]), "{got:?}");
}

#[test]
fn lab_white_and_black() {
    let f = File::new(9, 8, 3, 2, 1);
    let rows = vec![vec![255, 0], vec![128, 128], vec![128, 128]];
    let p = read(&f.raw(&rows), 10).unwrap();
    assert_eq!(px(&p, 0, 0), [255, 255, 255]);
    assert_eq!(px(&p, 1, 0), [0, 0, 0]);
}

/// A PSB: an eight-byte layer section and four-byte row lengths.
#[test]
fn a_psb_is_read_as_a_psd() {
    let mut f = File::new(3, 8, 3, 5, 3);
    f.big = true;
    let colour = |x: u32, y: u32| [x as u8 * 40, y as u8 * 60, 1];
    let rows = rgb_rows(5, 3, colour);
    let p = read(&f.packed(&rows), 10).unwrap();
    assert_eq!(px(&p, 4, 2), colour(4, 2));
}

fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut b = b"8BIM".to_vec();
    b.extend_from_slice(&id.to_be_bytes());
    b.push(name.len() as u8);
    b.extend_from_slice(name);
    if (1 + name.len()) % 2 == 1 {
        b.push(0);
    }
    b.extend_from_slice(&(data.len() as u32).to_be_bytes());
    b.extend_from_slice(data);
    if data.len() % 2 == 1 {
        b.push(0);
    }
    b
}

/// A ZIP-compressed composite is not read; the thumbnail among the
/// resources is there for it, past a resource with an odd name and length.
#[test]
fn the_thumbnail_stands_in_for_a_zipped_composite() {
    let mut f = File::new(3, 8, 3, 2, 2);
    let mut thumb = 1u32.to_be_bytes().to_vec();
    thumb.extend_from_slice(&[0; 24]);
    thumb.extend_from_slice(b"\xFF\xD8jpeg\xFF\xD9");
    f.resources = [
        resource(1005, b"odd", &[1, 2, 3]),
        resource(1036, b"", &thumb),
    ]
    .concat();
    let mut bytes = f.head();
    bytes.extend_from_slice(&3u16.to_be_bytes());
    bytes.extend_from_slice(&[0; 40]);
    assert!(matches!(read(&bytes, 10), Err(Error::Unsupported(_))));
    let t = thumbnail(Cursor::new(&bytes)).unwrap().unwrap();
    assert_eq!(t.jpeg, b"\xFF\xD8jpeg\xFF\xD9");
    assert!(!t.bgr);
    f.resources.clear();
    assert_eq!(thumbnail(Cursor::new(f.head())).unwrap(), None);
}

#[test]
fn other_files_are_not_psd() {
    assert!(matches!(
        read(b"\x89PNG\r\n\x1a\n and more than twenty-six bytes", 10),
        Err(Error::NotPsd)
    ));
    assert!(matches!(read(b"8BPS", 10), Err(Error::NotPsd)));
}

/// Cut short anywhere, or with any byte changed, a file is an error or a
/// picture — never a panic, and never a long wait.
#[test]
fn a_damaged_file_is_an_error_not_a_panic() {
    let colour = |x: u32, y: u32| [(x * 3) as u8, (y * 5) as u8, (x ^ y) as u8];
    let mut f = File::new(3, 8, 3, 70, 9);
    f.resources = resource(1036, b"", &[0; 40]);
    let rows = rgb_rows(70, 9, colour);
    for whole in [f.raw(&rows), f.packed(&rows)] {
        for cut in 0..whole.len() {
            let _ = read(&whole[..cut], 16);
            let _ = thumbnail(Cursor::new(&whole[..cut]));
        }
        let started = std::time::Instant::now();
        for i in 0..whole.len() {
            for v in [0x00, 0x7F, 0x80, 0xFF] {
                let mut bad = whole.clone();
                bad[i] = v;
                let _ = read(&bad, 16);
                let _ = thumbnail(Cursor::new(&bad));
            }
        }
        assert!(started.elapsed().as_secs() < 20);
    }
}

/// A header that claims the format's largest picture over a few bytes ends
/// at the first row it cannot hold.
#[test]
fn a_claimed_size_the_file_cannot_hold_ends_early() {
    let mut f = File::new(3, 8, 3, 30_000, 30_000);
    let mut bytes = f.head();
    bytes.extend_from_slice(&1u16.to_be_bytes());
    bytes.extend_from_slice(&[0; 64]);
    let started = std::time::Instant::now();
    assert!(read(&bytes, 512).is_err());
    f.big = true;
    f.w = 300_000;
    f.h = 300_000;
    let mut bytes = f.head();
    bytes.extend_from_slice(&0u16.to_be_bytes());
    bytes.extend_from_slice(&[0; 64]);
    assert!(read(&bytes, 512).is_err());
    assert!(started.elapsed().as_millis() < 2000);
}

#[test]
fn packbits_never_overruns() {
    let mut dst = [9u8; 4];
    unpack(&[0x7F, 1, 2], &mut dst);
    assert_eq!(dst, [1, 2, 0, 0]);
    unpack(&[0x81, 7, 0x80, 0xFE], &mut dst);
    assert_eq!(dst, [7, 7, 7, 7]);
    let row: Vec<u8> = (0..500).map(|i| (i / 9) as u8).collect();
    let mut back = vec![0u8; 500];
    unpack(&pack(&row), &mut back);
    assert_eq!(back, row);
}
