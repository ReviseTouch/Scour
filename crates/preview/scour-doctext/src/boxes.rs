//! What is packed into one file for a machine and not for a person: a Mac's
//! disk image and its installer, an Electron program's archive, the first
//! disk of a Linux machine starting, a file system pressed into a file. What
//! each says of itself, and the files in those that list them.

mod asar;
mod cpio;
mod dmg;
mod xar;

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, listed, said};

/// Files listed at most.
const MOST: usize = 20_000;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let head = b.head();
    let read = if b.len() > 512 && b.get(b.len() - 512, 4) == Some(b"koly") {
        dmg::read(b)
    } else if head.starts_with(b"xar!") {
        xar::read(b)
    } else if head.starts_with(b"070701") || head.starts_with(b"070702") {
        cpio::read(b)
    } else if head.starts_with(b"hsqs") {
        squashed(b)
    } else {
        asar::read(b)?
    };
    Some(read.ok_or_else(|| "its table is cut short".into()))
}

/// Files by name and size under their heading.
fn files(out: &mut Builder, rows: &[Vec<String>]) {
    if !rows.is_empty() {
        out.part("Contents");
        let aligns = vec![Align::Left, Align::Right];
        listed(out, &["Name", "Size"], aligns, rows);
    }
}

/// A squashfs: only its head is plain.
fn squashed(b: &Ends) -> Option<Flow> {
    let mut out = Builder::default();
    out.say_caption(&said("File system pressed into a file (SquashFS)"));
    let mut f = Facts::default();
    f.put("Created", crate::when(i64::from(b.u32(8, Little)?)));
    let packers = ["", "gzip", "LZMA", "LZO", "xz", "LZ4", "Zstandard"];
    let packer = packers.get(usize::from(b.u16(20, Little)?));
    f.put("Packed with", packer.copied().unwrap_or_default());
    crate::program::count(&mut f, "Files and folders", b.u32(4, Little)? as usize);
    f.draw(&mut out);
    Some(out.finish())
}

#[cfg(test)]
mod tests;
