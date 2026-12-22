//! Pictures of a few pixels, written by hand.

use super::*;

fn element(out: &mut Vec<u8>, tag: (u16, u16), kind: &[u8; 2], v: &[u8]) {
    out.extend(tag.0.to_le_bytes());
    out.extend(tag.1.to_le_bytes());
    out.extend(kind);
    if matches!(kind, b"OW" | b"OB" | b"SQ") {
        out.extend([0, 0]);
        out.extend((v.len() as u32).to_le_bytes());
    } else {
        out.extend((v.len() as u16).to_le_bytes());
    }
    out.extend(v);
}

/// Two by one, of sixteen bits, twelve of them kept.
fn file(syntax: &[u8], more: &[((u16, u16), &[u8; 2], &[u8])], pixels: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b.extend(b"DICM");
    element(&mut b, (2, 0x10), b"UI", syntax);
    // A list of no length, with another in it, is passed over.
    b.extend([8, 0, 0x40, 0x11, b'S', b'Q', 0, 0, 255, 255, 255, 255]);
    b.extend([0xfe, 0xff, 0, 0xe0, 255, 255, 255, 255]);
    element(&mut b, (8, 0x60), b"CS", b"MR");
    b.extend([0xfe, 0xff, 0x0d, 0xe0, 0, 0, 0, 0]);
    b.extend([0xfe, 0xff, 0xdd, 0xe0, 0, 0, 0, 0]);
    element(&mut b, (0x28, 0x10), b"US", &[1, 0]);
    element(&mut b, (0x28, 0x11), b"US", &[2, 0]);
    element(&mut b, (0x28, 0x100), b"US", &[16, 0]);
    element(&mut b, (0x28, 0x101), b"US", &[12, 0]);
    for (tag, kind, v) in more {
        element(&mut b, *tag, kind, v);
    }
    b.extend(pixels);
    b
}

fn plain(v: [u16; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    let bytes: Vec<u8> = v.into_iter().flat_map(u16::to_le_bytes).collect();
    element(&mut out, (0x7fe0, 0x10), b"OW", &bytes);
    out
}

fn greys(b: &[u8]) -> Vec<u8> {
    draw(b, 64).unwrap().to_luma8().into_raw()
}

const LITTLE: &[u8] = b"1.2.840.10008.1.2.1\0";

#[test]
fn greys_are_by_the_window_or_from_darkest_to_brightest() {
    assert_eq!(greys(&file(LITTLE, &[], &plain([100, 300]))), [0, 255]);
    let window: &[((u16, u16), &[u8; 2], &[u8])] = &[
        ((0x28, 0x1050), b"DS", b"100\\40"),
        ((0x28, 0x1051), b"DS", b"200 "),
    ];
    assert_eq!(greys(&file(LITTLE, window, &plain([100, 300]))), [127, 255]);
    let dark: &[((u16, u16), &[u8; 2], &[u8])] = &[((0x28, 4), b"CS", b"MONOCHROME1 ")];
    assert_eq!(greys(&file(LITTLE, dark, &plain([100, 300]))), [255, 0]);
    // Twelve bits with a sign: 0xfff is one below nothing.
    let signed: &[((u16, u16), &[u8; 2], &[u8])] = &[((0x28, 0x103), b"US", &[1, 0])];
    assert_eq!(greys(&file(LITTLE, signed, &plain([0xfff, 1]))), [0, 255]);
}

#[test]
fn runs_are_unpacked_a_byte_of_each_at_a_time() {
    let mut runs = vec![0u8; 64];
    runs[0] = 2;
    runs[4] = 64;
    runs[8] = 66;
    // The high bytes, one twice; then the low ones as they are.
    runs.extend([255, 1, 1, 0, 200]);
    let mut b = vec![0xe0, 0x7f, 0x10, 0, b'O', b'B', 0, 0, 255, 255, 255, 255];
    b.extend([0xfe, 0xff, 0, 0xe0, 0, 0, 0, 0]);
    b.extend([0xfe, 0xff, 0, 0xe0, runs.len() as u8, 0, 0, 0]);
    b.extend(&runs);
    let b = file(b"1.2.840.10008.1.2.5\0", &[], &b);
    assert_eq!(greys(&b), [0, 255]);
    assert!(draw(&b[..200], 64).is_none());
}
