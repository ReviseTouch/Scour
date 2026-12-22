//! MATLAB's variables by name, size and kind. Its files since 7.3 are HDF5's,
//! of which only what the first line says is shown.

use std::io::Read as _;

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::ends::{Ends, Order};
use crate::facts::{Facts, listed, said};
use crate::program::count;

const MOST: usize = 10_000;
/// Of a packed variable, what holds its name and size.
const HEAD: u64 = 4096;

const KINDS: [&str; 16] = [
    "", "cell", "struct", "object", "char", "sparse", "double", "single", "int8", "uint8", "int16",
    "uint16", "int32", "uint32", "int64", "uint64",
];

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let order = match b.get(126, 2)? {
        b"IM" => Order::Little,
        b"MI" => Order::Big,
        _ => return None,
    };
    let line = String::from_utf8_lossy(b.get(0, 116)?).into_owned();
    let mut out = Builder::default();
    out.say_caption(&said("MATLAB data"));
    let mut f = Facts::default();
    let of = |name: &str| {
        let (_, rest) = line.split_once(name)?;
        Some(rest.split([',', '\0']).next()?.trim().to_owned())
    };
    f.put("Made with", of("Platform:").unwrap_or_default());
    let created = of("Created on:").unwrap_or_default();
    f.put(
        "Created",
        created.split(" HDF5").next().unwrap_or_default().trim(),
    );
    if b.u16(124, order)? >= 0x0200 {
        f.put("Kept as", "HDF5");
        f.draw(&mut out);
        return Some(out.finish());
    }
    let mut rows = Vec::new();
    let mut at = 128;
    while rows.len() < MOST {
        let (Some(kind), Some(len)) = (b.u32(at, order), b.u32(at + 4, order)) else {
            break;
        };
        at += 8;
        let data = b.after(at);
        let row = match kind {
            15 => {
                let mut head = Vec::new();
                // One cut short still gives its start.
                let _ = flate2::read::ZlibDecoder::new(data)
                    .take(HEAD)
                    .read_to_end(&mut head);
                variable(&Ends::whole(head.get(8..).unwrap_or_default()), order)
            }
            14 => variable(&Ends::whole(data), order),
            _ => None,
        };
        rows.extend(row);
        at += u64::from(len);
    }
    count(&mut f, "Variables", rows.len());
    f.draw(&mut out);
    let aligns = vec![Align::Left, Align::Left, Align::Left];
    listed(&mut out, &["Name", "Shape", "Kind"], aligns, &rows);
    Some(out.finish())
}

/// A variable's kind, sides and name, in that order.
fn variable(b: &Ends, order: Order) -> Option<Vec<String>> {
    let kind = b.u32(8, order)? & 0xff;
    let sides = b.u32(20, order)?;
    let shape: Vec<String> = (0..u64::from(sides / 4).min(16))
        .map_while(|n| b.u32(24 + n * 4, order))
        .map(|n| n.to_string())
        .collect();
    let at = 24 + u64::from(sides).next_multiple_of(8);
    // A short name lies beside its own length.
    let head = b.u32(at, order)?;
    let name = if head >> 16 != 0 {
        b.get(at + 4, (head >> 16).min(4) as usize)?
    } else {
        b.get(at + 8, b.u32(at + 4, order)? as usize)?
    };
    Some(vec![
        String::from_utf8_lossy(name).into_owned(),
        shape.join(" × "),
        KINDS.get(kind as usize)?.to_string(),
    ])
}
