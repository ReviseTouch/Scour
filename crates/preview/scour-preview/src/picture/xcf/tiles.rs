//! A layer's pixels: tiles of 64 by 64, each packed on its own.

use std::io::Read as _;

use super::{Of, Precision, Xcf};

const TILE: usize = 64;

/// The pixels under one place in the file, as numbers from 0 to 1, `parts` of
/// them a pixel; each tile handed on with where it is and how wide.
pub(super) fn each(
    of: &Of,
    place: usize,
    parts: usize,
    mut put: impl FnMut((usize, usize), usize, &[f32]),
) -> Option<()> {
    let file = of.file;
    // A set of ever smaller copies, of which the first is the picture.
    let bytes = file.u32(place + 8)? as usize;
    let (level, _) = file.place(place + 12)?;
    let (w, h) = (file.u32(level)? as usize, file.u32(level + 4)? as usize);
    if bytes != parts * of.precision.bytes || w > 1 << 18 || h > 1 << 18 {
        return None;
    }
    let mut at = level + 8;
    for y in (0..h).step_by(TILE) {
        for x in (0..w).step_by(TILE) {
            let (tile, next) = file.place(at)?;
            at = next;
            if tile == 0 {
                return Some(());
            }
            let (tw, th) = (TILE.min(w - x), TILE.min(h - y));
            if let Some(raw) = unpacked(file, tile, of.packed, tw * th, bytes) {
                put((x, y), tw, &numbers(&raw, of.precision));
            }
        }
    }
    Some(())
}

/// A tile's samples one pixel after another, whatever packed it.
fn unpacked(file: Xcf, at: usize, packed: u8, pixels: usize, bytes: usize) -> Option<Vec<u8>> {
    let b = file.b.get(at..)?;
    match packed {
        0 => Some(b.get(..pixels * bytes)?.to_vec()),
        1 => {
            let mut out = vec![0u8; pixels * bytes];
            let mut b = b.iter().copied();
            for part in 0..bytes {
                runs(&mut b, pixels, |n, v| out[n * bytes + part] = v)?;
            }
            Some(out)
        }
        _ => {
            let mut out = Vec::with_capacity(pixels * bytes);
            flate2::read::ZlibDecoder::new(b)
                .take((pixels * bytes) as u64)
                .read_to_end(&mut out)
                .ok()?;
            (out.len() == pixels * bytes).then_some(out)
        }
    }
}

/// One byte of every pixel in turn: runs of one value, or values as they are,
/// with a longer count where 127 or 128 stands for it.
fn runs(
    b: &mut impl Iterator<Item = u8>,
    len: usize,
    mut put: impl FnMut(usize, u8),
) -> Option<()> {
    let mut n = 0;
    while n < len {
        let c = b.next()?;
        let mut long = || Some(usize::from(b.next()?) << 8 | usize::from(b.next()?));
        let (count, same) = match c {
            0..=126 => (usize::from(c) + 1, true),
            127 => (long()?, true),
            128 => (long()?, false),
            129.. => (256 - usize::from(c), false),
        };
        if count > len - n {
            return None;
        }
        let first = if same { b.next()? } else { 0 };
        for _ in 0..count {
            put(n, if same { first } else { b.next()? });
            n += 1;
        }
    }
    Some(())
}

fn numbers(raw: &[u8], p: Precision) -> Vec<f32> {
    match (p.bytes, p.float) {
        (1, _) => raw.iter().map(|&v| f32::from(v) / 255.0).collect(),
        (2, false) => each_of(raw, |b| f32::from(u16::from_be_bytes(b)) / 65535.0),
        (2, true) => each_of(raw, |b| half(u16::from_be_bytes(b))),
        (4, false) => each_of(raw, |b| u32::from_be_bytes(b) as f32 / u32::MAX as f32),
        (4, true) => each_of(raw, f32::from_be_bytes),
        _ => each_of(raw, |b| f64::from_be_bytes(b) as f32),
    }
}

fn each_of<const N: usize>(raw: &[u8], of: impl Fn([u8; N]) -> f32) -> Vec<f32> {
    let clean = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    raw.as_chunks::<N>()
        .0
        .iter()
        .map(|b| clean(of(*b)))
        .collect()
}

/// A number of sixteen bits: a sign, five of size, ten of itself.
fn half(v: u16) -> f32 {
    let (size, part) = (i32::from(v >> 10 & 31), f32::from(v & 1023) / 1024.0);
    let whole = match size {
        0 => part * 2f32.powi(-14),
        31 => 1.0,
        _ => (1.0 + part) * 2f32.powi(size - 15),
    };
    if v & 0x8000 != 0 { -whole } else { whole }
}
