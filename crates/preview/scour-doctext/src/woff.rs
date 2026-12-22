//! A font as a page is sent it (`.woff`, `.woff2`): the plain font it was
//! made from, put together again, then drawn as one.

mod glyphs;

use std::io::Read as _;

use scour_flow::Flow;

use crate::ends::{Ends, Order::Big};

/// A font unpacked at most.
const MOST: usize = 64 << 20;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let font = match b.head().get(..4)? {
        b"wOFF" => first(b.head()),
        b"wOF2" => second(b.head()),
        _ => return None,
    };
    Some(
        font.ok_or_else(|| "its tables could not be unpacked".to_owned())
            .and_then(|f| crate::font::flow(&f)),
    )
}

type Tables = Vec<([u8; 4], Vec<u8>)>;

/// A font's file from its tables.
fn joined(flavour: u32, mut tables: Tables) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let mut out = flavour.to_be_bytes().to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    // Three numbers for a search nobody here makes.
    out.extend([0; 6]);
    let mut at = 12 + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend([0; 4]);
        out.extend((at as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// Each table packed on its own, where that made it smaller.
fn first(bytes: &[u8]) -> Option<Vec<u8>> {
    let b = Ends::whole(bytes);
    let count = u64::from(b.u16(12, Big)?);
    let mut tables = Tables::new();
    let mut total = 0;
    for n in 0..count {
        let at = 44 + n * 20;
        let word = |k: u64| Some(b.u32(at + k * 4, Big)? as usize);
        let (from, packed, len) = (word(1)?, word(2)?, word(3)?);
        total += len;
        if total > MOST {
            return None;
        }
        let data = bytes.get(from..from.checked_add(packed)?)?;
        let mut out = Vec::with_capacity(len);
        if packed < len {
            flate2::read::ZlibDecoder::new(data)
                .take(len as u64)
                .read_to_end(&mut out)
                .ok()?;
        } else {
            out.extend(data);
        }
        tables.push((b.get(at, 4)?.try_into().ok()?, out));
    }
    Some(joined(b.u32(4, Big)?, tables))
}

/// The tables a number stands for.
const TAGS: &[u8; 252] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

/// A number of as many bytes as it needs, seven bits in each.
fn long(b: &mut &[u8]) -> Option<usize> {
    let mut out = 0usize;
    for _ in 0..5 {
        let (&c, rest) = b.split_first()?;
        *b = rest;
        out = out << 7 | usize::from(c & 0x7f);
        if c & 0x80 == 0 {
            return Some(out);
        }
    }
    None
}

struct Entry {
    tag: [u8; 4],
    changed: bool,
    /// Its length as it is packed.
    len: usize,
}

/// All of them packed as one, the shapes written another way first.
fn second(bytes: &[u8]) -> Option<Vec<u8>> {
    let b = Ends::whole(bytes);
    let flavour = b.u32(4, Big)?;
    if flavour == u32::from_be_bytes(*b"ttcf") {
        return None;
    }
    let mut rest = bytes.get(48..)?;
    let mut entries = Vec::new();
    for _ in 0..b.u16(12, Big)? {
        let (&flags, after) = rest.split_first()?;
        rest = after;
        let tag = match usize::from(flags & 63) {
            63 => {
                let (tag, after) = rest.split_first_chunk::<4>()?;
                rest = after;
                *tag
            }
            n => TAGS.as_chunks::<4>().0[n],
        };
        let shapes = matches!(&tag, b"glyf" | b"loca");
        let changed = if shapes {
            flags >> 6 == 0
        } else {
            flags >> 6 != 0
        };
        let len = long(&mut rest)?;
        let len = if changed { long(&mut rest)? } else { len };
        entries.push(Entry { tag, changed, len });
    }
    let total: usize = entries.iter().map(|e| e.len).sum();
    if total > MOST {
        return None;
    }
    let mut data = Vec::with_capacity(total);
    brotli_decompressor::Decompressor::new(rest, 4096)
        .take(total as u64)
        .read_to_end(&mut data)
        .ok()?;
    let mut tables = Tables::new();
    let (mut shapes, mut widths) = (None, None);
    let mut data = data.as_slice();
    for e in entries {
        let (part, after) = data.split_at_checked(e.len)?;
        data = after;
        match (&e.tag, e.changed) {
            (b"glyf", true) => shapes = Some(glyphs::made(part)?),
            (b"loca", true) => {}
            (b"hmtx", true) => widths = Some(part),
            _ => tables.push((e.tag, part.to_vec())),
        }
    }
    if let Some(shapes) = shapes {
        if let Some(head) = tables.iter_mut().find(|t| &t.0 == b"head") {
            // Where each shape is is written in four bytes now.
            head.1.get_mut(50..52)?.copy_from_slice(&[0, 1]);
        }
        if let Some(packed) = widths {
            let across = tables.iter().find(|t| &t.0 == b"hhea")?;
            let count = Ends::whole(&across.1).u16(34, Big)?;
            let widths = glyphs::widths(packed, usize::from(count), &shapes.left)?;
            tables.push((*b"hmtx", widths));
        }
        tables.push((*b"glyf", shapes.glyf));
        tables.push((*b"loca", shapes.loca));
    }
    Some(joined(flavour, tables))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn a_first_kind_is_the_font_it_was() {
        let (a, b) = (vec![7u8; 300], vec![1u8, 2, 3]);
        let mut w = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        w.write_all(&a).unwrap();
        let packed = w.finish().unwrap();
        let mut f = b"wOFF\0\x01\0\0".to_vec();
        f.extend([0, 0, 0, 0, 0, 2]);
        f.resize(44, 0);
        let start = 44 + 40;
        for (tag, at, len, whole) in [
            (b"head", start, packed.len(), 300),
            (b"cmap", start + packed.len(), 3, 3),
        ] {
            f.extend(tag);
            for v in [at, len, whole, 0] {
                f.extend((v as u32).to_be_bytes());
            }
        }
        f.extend(&packed);
        f.extend(&b);
        let font = first(&f).unwrap();
        // Sorted by name, each where its entry says.
        assert_eq!(&font[12..16], b"cmap");
        assert_eq!(&font[28..32], b"head");
        assert_eq!(font[44..47], b[..]);
        assert_eq!(font[48..348], a[..]);
    }

    #[test]
    fn numbers_take_the_bytes_they_need() {
        assert_eq!(long(&mut &[0x3f][..]), Some(63));
        assert_eq!(long(&mut &[0x81, 0][..]), Some(128));
        assert_eq!(long(&mut &[0x80; 9][..]), None);
        assert_eq!(&TAGS.as_chunks::<4>().0[10], b"glyf");
        assert_eq!(&TAGS.as_chunks::<4>().0[62], b"Sill");
    }
}
