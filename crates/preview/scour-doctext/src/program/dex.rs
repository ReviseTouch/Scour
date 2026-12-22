//! An Android program's code (`.dex`): how much of it there is, and the
//! classes in it.

use std::collections::BTreeMap;

use scour_flow::{Align, Flow};

use super::{count, title};
use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, listed, said};

const MOST: u64 = 100_000;

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    let u32_at = |at: u64| b.u32(at, Little);
    let version = b.text(4, 4).ok_or("cut short")?;
    let size = |at: u64| u32_at(at).unwrap_or(0) as usize;
    let mut f = Facts::default();
    f.put("Format", version);
    count(&mut f, "Classes", size(0x60));
    count(&mut f, "Methods", size(0x58));
    count(&mut f, "Fields", size(0x50));
    count(&mut f, "Text", size(0x38));

    // A class names a type, and a type names a string.
    let string = |n: u32| -> Option<String> {
        let at = u64::from(u32_at(u64::from(u32_at(0x3c)?) + u64::from(n) * 4)?);
        let skip = b.after(at).iter().take_while(|&&c| c & 0x80 != 0).count() as u64;
        b.text(at + skip + 1, 512)
    };
    let mut packages: BTreeMap<String, usize> = BTreeMap::new();
    let (classes, types) = (u32_at(0x64).unwrap_or(0), u32_at(0x44).unwrap_or(0));
    for n in 0..(size(0x60) as u64).min(MOST) {
        let name = u32_at(u64::from(classes) + n * 32)
            .and_then(|t| u32_at(u64::from(types) + u64::from(t) * 4))
            .and_then(string);
        let Some(name) = name else { break };
        let name = name.trim_start_matches('L').trim_end_matches(';');
        let package = name.rsplit_once('/').map_or("", |(p, _)| p);
        *packages.entry(package.replace('/', ".")).or_default() += 1;
    }
    let mut packages: Vec<(String, usize)> = packages.into_iter().collect();
    packages.sort_by_key(|p| std::cmp::Reverse(p.1));

    let mut out = Builder::default();
    title(&mut out, "", &said("Code of an Android app"));
    f.draw(&mut out);
    if !packages.is_empty() {
        out.part("Packages in it");
        let rows: Vec<Vec<String>> = packages
            .into_iter()
            .map(|(name, n)| vec![name, scour_mesh::grouped(n)])
            .collect();
        listed(
            &mut out,
            &["Package", "Classes"],
            vec![Align::Left, Align::Right],
            &rows,
        );
    }
    Ok(out.finish())
}
