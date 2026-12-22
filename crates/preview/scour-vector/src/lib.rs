//! Drawings made of lines, as SVG: Windows' metafiles, and what CAD programs
//! exchange (`dxf`). A metafile is a recording of the calls a
//! program made to draw a picture — GDI's — and this plays them back onto
//! SVG instead of a screen: EMF (`emf`), the 16-bit WMF before it (`wmf`),
//! and either gzipped, as `.emz` and `.wmz` are.
//!
//! What is drawn: lines, curves and shapes with their pens and brushes,
//! hatches and pattern brushes, paths, clipping, text in its font, size,
//! angle and code page, bitmaps as PNG, gradients. What is not: EMF+ records
//! (a file that has only those draws nothing; one that also keeps GDI's
//! fallback, as Office writes them, is drawn from that), raster operations
//! past the common ones, and text recorded as glyph numbers.
//!
//! Reads no file and writes none: bytes in, SVG out.

mod dib;
mod dxf;
mod emf;
mod gdi;
mod svg;
mod wmf;
mod xform;

pub use dxf::{dxf, is_dxf};

#[cfg(test)]
mod tests;

/// A file drawn: its SVG, and its size as it would be printed, in CSS
/// pixels (96 to the inch).
#[derive(Debug, Clone)]
pub struct Drawing {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

/// The most a gzipped metafile is let out to.
const MOST_UNZIPPED: u64 = 64 << 20;

/// An Enhanced Metafile: its header record, and the signature in it.
pub fn is_emf(head: &[u8]) -> bool {
    head.len() >= 44 && head[..4] == [1, 0, 0, 0] && &head[40..44] == b" EMF"
}

/// A Windows Metafile: Aldus' placeable header, or the plain one — a file on
/// disk (1) or in memory (2), nine words long, version 1 or 3.
pub fn is_wmf(head: &[u8]) -> bool {
    let word = |at: usize| {
        head.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    head.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
        || (matches!(word(0), Some(1 | 2))
            && word(2) == Some(9)
            && matches!(word(4), Some(0x0100 | 0x0300)))
}

/// Either, or a gzip that may be one (`.emz`, `.wmz`): what a face asks of
/// a file's first bytes before it is read whole.
pub fn is_metafile(head: &[u8]) -> bool {
    is_emf(head) || is_wmf(head) || head.starts_with(&[0x1f, 0x8b])
}

/// The metafile in `bytes` drawn, gzipped or not. None when it is neither
/// kind, or draws nothing.
pub fn draw(bytes: &[u8]) -> Option<Drawing> {
    let unzipped;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        unzipped = gunzip(bytes)?;
        unzipped.as_slice()
    } else {
        bytes
    };
    if is_emf(bytes) {
        emf::draw(bytes)
    } else if is_wmf(bytes) {
        wmf::draw(bytes)
    } else {
        None
    }
}

fn gunzip(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(bytes)
        .take(MOST_UNZIPPED + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= MOST_UNZIPPED).then_some(out)
}

/// Little-endian reads that answer zero past the end: a short record reads
/// as zeros, never as a panic.
pub(crate) trait Le {
    fn u8_at(&self, at: usize) -> u8;
    fn u16_at(&self, at: usize) -> u16;
    fn i16_at(&self, at: usize) -> i16 {
        self.u16_at(at) as i16
    }
    fn u32_at(&self, at: usize) -> u32;
    fn i32_at(&self, at: usize) -> i32 {
        self.u32_at(at) as i32
    }
    fn f32_at(&self, at: usize) -> f32 {
        f32::from_bits(self.u32_at(at))
    }
}

impl Le for [u8] {
    fn u8_at(&self, at: usize) -> u8 {
        self.get(at).copied().unwrap_or(0)
    }
    fn u16_at(&self, at: usize) -> u16 {
        self.get(at..at.saturating_add(2))
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32_at(&self, at: usize) -> u32 {
        self.get(at..at.saturating_add(4))
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}
