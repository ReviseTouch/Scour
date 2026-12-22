//! Programs, libraries and what they are linked from, told by their first
//! bytes: what each says of itself — its name, version and maker, the
//! machine it runs on, what it needs — and never a byte of it run.

mod ar;
mod class;
mod dex;
mod elf;
pub(crate) mod icon;
mod macho;
mod pe;
mod pyc;
mod version;
mod wasm;

use scour_flow::{Align, Flow, Said};

use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::{Facts, listed, said};

/// The reader `b`'s first bytes ask for, if one here does.
pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let head = b.head();
    Some(match head.get(..4)? {
        [b'M', b'Z', ..] => pe::flow(b),
        [0x7f, b'E', b'L', b'F'] => elf::flow(b),
        [0xce | 0xcf, 0xfa, 0xed, 0xfe] => macho::flow(b),
        // A Java class's versions start at 45; no Mac program holds as many
        // machines.
        [0xca, 0xfe, 0xba, 0xbe] if head.get(4..8)? < &[0, 0, 0, 40][..] => macho::flow(b),
        [0xca, 0xfe, 0xba, 0xbe] => class::flow(b),
        [0, b'a', b's', b'm'] => wasm::flow(b),
        [b'd', b'e', b'x', b'\n'] => dex::flow(b),
        [b'!', b'<', b'a', b'r'] => ar::flow(b),
        [_, _, b'\r', b'\n'] if pyc::version(b).is_some() => pyc::flow(b),
        _ => return None,
    })
}

/// A program's drawing begun: its picture, its name and what it is.
pub(crate) fn title(out: &mut Builder, name: &str, what: &Said) {
    if !name.trim().is_empty() {
        out.heading(2);
        out.words(name.trim(), false);
        out.end_heading();
    }
    out.say_caption(what);
}

/// One column of names under a heading that counts them, nothing for none.
pub(crate) fn names(out: &mut Builder, part: &str, head: &str, names: &[String]) {
    if names.is_empty() {
        return;
    }
    out.part(part);
    let rows: Vec<Vec<String>> = names.iter().map(|n| vec![n.clone()]).collect();
    listed(out, &[head], vec![Align::Left], &rows);
}

/// How many, as a fact; nothing for none.
pub(crate) fn count(f: &mut Facts, label: &str, n: usize) {
    if n > 0 {
        f.put(label, crate::facts::number(n));
    }
}

/// A machine a program is made for, as its maker calls it.
pub(crate) fn machine(name: &str) -> Said {
    said(match name {
        "x86_64" => "64-bit Intel and AMD (x86-64)",
        "x86" => "32-bit Intel and AMD (x86)",
        "arm64" => "64-bit ARM (arm64)",
        "arm" => "32-bit ARM",
        _ => return Said::new("{}").with(name),
    })
}
