//! A Mac's disk image (`.dmg`): its end says where a list of its partitions
//! is. What is on them is packed and in a file system of Apple's, and is not
//! read.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::ends::{Ends, Order::Big};
use crate::facts::{Facts, listed, said};

const SECTOR: u64 = 512;

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let end = b.len() - 512;
    let (at, len) = (b.u64(end + 216, Big)?, b.u64(end + 224, Big)?);
    let sectors = b.u64(end + 492, Big)?;
    let list = b.get(at, usize::try_from(len).ok()?)?;
    let list = std::str::from_utf8(list).ok()?;
    let mut parts: Vec<Vec<String>> = Vec::new();
    // Each partition's map is written as text; its head says how long it is.
    let (_, blocks) = list.split_once("<key>blkx</key>")?;
    let blocks = blocks.split_once("</array>")?.0;
    let mut packers: Vec<&str> = Vec::new();
    for one in blocks.split("<dict>").skip(1) {
        let name = inside(one, "<key>Name</key>", "string").unwrap_or_default();
        let map = decoded(inside(one, "<key>Data</key>", "data")?);
        let map = Ends::whole(&map);
        for n in 0..u64::from(map.u32(200, Big)?) {
            let packer = match map.u32(204 + n * 40, Big) {
                Some(0x8000_0004) => "ADC",
                Some(0x8000_0005) => "zlib",
                Some(0x8000_0006) => "bzip2",
                Some(0x8000_0007) => "LZFSE",
                Some(0x8000_0008) => "LZMA",
                Some(_) => continue,
                None => break,
            };
            if !packers.contains(&packer) {
                packers.push(packer);
            }
        }
        let size = map.u64(16, Big)?.saturating_mul(SECTOR);
        parts.push(vec![name.replace("&amp;", "&"), scour_extract::size(size)]);
    }
    let mut out = Builder::default();
    out.say_caption(&said("Mac disk image"));
    let mut f = Facts::default();
    f.put(
        "Size unpacked",
        scour_extract::size(sectors.saturating_mul(SECTOR)),
    );
    f.put("Packed with", packers.join(", "));
    let signed = b.u64(end + 296, Big).is_some_and(|at| at > 0);
    if signed {
        f.put("Signature", said("Signed"));
    }
    f.draw(&mut out);
    out.part("Partitions");
    let aligns = vec![Align::Left, Align::Right];
    listed(&mut out, &["Name", "Size"], aligns, &parts);
    Some(out.finish())
}

/// The text of the first `tag` after `key`.
fn inside<'a>(text: &'a str, key: &str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(key)?;
    let (_, rest) = rest.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

fn decoded(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut have, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        have = have << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((have >> bits) as u8);
        }
    }
    out
}
