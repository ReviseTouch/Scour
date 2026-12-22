//! A Mac, iPhone or iPad program or library (`.dylib`, `.o`, `.bundle`, and
//! what has no extension): the machines it runs on, the system it asks for,
//! who signed it, and the libraries it uses.

use scour_flow::{Flow, Said};

use super::{machine, names, title};
use crate::build::Builder;
use crate::ends::{Ends, Order, Order::Big};
use crate::facts::{Facts, hex, said};

const MOST: u32 = 4096;

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    let machines = machines(b);
    // The first that can be read says it for them all: one program, built
    // from one source for each machine.
    let one = machines
        .iter()
        .find_map(|m| m.read.as_ref())
        .ok_or("cut short")?;
    let mut out = Builder::default();
    let own = one.name.rsplit('/').next().unwrap_or_default();
    title(&mut out, own, &one.what());

    let mut f = Facts::default();
    f.put("Installed as", one.name.clone());
    f.put("Version", one.version.clone());
    if machines.len() == 1 {
        f.put("Runs on", machine(machines[0].name));
    } else {
        let all: Vec<&str> = machines.iter().map(|m| m.name).collect();
        f.put("Runs on", all.join(", "));
    }
    f.put("Needs", one.needs.clone());
    f.put("Built with", one.sdk.clone());
    f.put("Identifier", one.identifier.clone());
    match (&one.team, one.signed) {
        (Some(team), _) => f.put(
            "Signature",
            said("signed by the developer team {}; not checked here").with(team),
        ),
        (None, true) => f.put("Signature", said("signed by no named developer")),
        (None, false) if one.kind != 1 => f.put("Signature", said("not signed")),
        _ => {}
    }
    if one.locked {
        f.put("Protection", said("encrypted by the App Store"));
    }
    f.put("Looks for libraries in", one.paths.join("\n"));
    f.put("Build number", one.build.clone());
    f.draw(&mut out);
    names(&mut out, "Libraries it uses", "Library", &one.libraries);
    Ok(out.finish())
}

/// One of the machines it was built for.
struct Built {
    name: &'static str,
    read: Option<Program>,
}

#[derive(Default)]
struct Program {
    kind: u32,
    name: String,
    version: String,
    needs: String,
    sdk: String,
    identifier: String,
    team: Option<String>,
    signed: bool,
    locked: bool,
    build: String,
    paths: Vec<String>,
    libraries: Vec<String>,
}

fn machines(b: &Ends) -> Vec<Built> {
    if b.u32(0, Big) != Some(0xcafe_babe) {
        let order = if b.u8(0) == Some(0xfe) {
            Order::Big
        } else {
            Order::Little
        };
        return vec![Built {
            name: name_of(b.u32(4, order).unwrap_or(0), b.u32(8, order).unwrap_or(0)),
            read: Program::read(b, 0),
        }];
    }
    (0..u64::from(b.u32(4, Big).unwrap_or(0).min(16)))
        .map_while(|n| {
            let at = 8 + n * 20;
            let from = u64::from(b.u32(at + 8, Big)?);
            Some(Built {
                name: name_of(b.u32(at, Big)?, b.u32(at + 4, Big)?),
                read: Program::read(b, from),
            })
        })
        .collect()
}

fn name_of(cpu: u32, sub: u32) -> &'static str {
    match (cpu, sub & 0x00ff_ffff) {
        (0x0100_0007, 8) => "x86_64h",
        (0x0100_0007, _) => "x86_64",
        (0x0100_000c, 2) => "arm64e",
        (0x0100_000c, _) => "arm64",
        (0x0200_000c, _) => "arm64_32",
        (7, _) => "x86",
        (12, _) => "arm",
        (18, _) => "PowerPC",
        (0x0100_0012, _) => "PowerPC 64",
        _ => "?",
    }
}

/// `X.Y.Z` packed in 32 bits; a last zero is left off.
fn packed(v: u32) -> String {
    let (x, y, z) = (v >> 16, v >> 8 & 0xff, v & 0xff);
    if z == 0 {
        format!("{x}.{y}")
    } else {
        format!("{x}.{y}.{z}")
    }
}

impl Program {
    /// The program starting at `from`, by the commands its loader follows.
    fn read(b: &Ends, from: u64) -> Option<Program> {
        let order = match b.get(from, 4)? {
            [0xce | 0xcf, 0xfa, 0xed, 0xfe] => Order::Little,
            [0xfe, 0xed, 0xfa, 0xce | 0xcf] => Order::Big,
            _ => return None,
        };
        let wide = b.get(from, 4)?.contains(&0xcf);
        let u32_at = |at: u64| b.u32(at, order);
        let mut p = Program {
            kind: u32_at(from + 12)?,
            ..Program::default()
        };
        let mut at = from + if wide { 32 } else { 28 };
        for _ in 0..u32_at(from + 16)?.min(MOST) {
            let (Some(command), Some(size)) = (u32_at(at), u32_at(at + 4)) else {
                break;
            };
            if size < 8 {
                break;
            }
            let field = |n: u64| u32_at(at + n).unwrap_or(0);
            // A string inside the command, by where it starts there.
            let words = |n: u64| {
                let start = field(n);
                b.text(at + u64::from(start), size.saturating_sub(start) as usize)
                    .unwrap_or_default()
            };
            match command & 0x7fff_ffff {
                0xd => {
                    p.name = words(8);
                    p.version = packed(field(16));
                }
                0xc | 0x18 | 0x1f | 0x20 | 0x23 => p.libraries.push(words(8)),
                0x1c => p.paths.push(words(8)),
                0x1b => p.build = hex(b.get(at + 8, 16).unwrap_or_default(), ""),
                0x24 => p.needs = format!("macOS {}", packed(field(8))),
                0x25 => p.needs = format!("iOS {}", packed(field(8))),
                0x32 => {
                    let system = match field(8) {
                        1 => "macOS",
                        2 => "iOS",
                        3 => "tvOS",
                        4 => "watchOS",
                        6 => "Mac Catalyst",
                        7 => "iOS Simulator",
                        8 => "tvOS Simulator",
                        9 => "watchOS Simulator",
                        11 => "visionOS",
                        12 => "visionOS Simulator",
                        _ => "",
                    };
                    p.needs = format!("{system} {}", packed(field(12)));
                    if field(16) != 0 {
                        p.sdk = format!("{system} SDK {}", packed(field(16)));
                    }
                }
                0x21 | 0x2c => p.locked = field(16) != 0,
                0x1d => {
                    p.signed = true;
                    p.signature(b, from + u64::from(field(8)));
                }
                _ => {}
            }
            at += u64::from(size);
        }
        Some(p)
    }

    /// The code directory's name for the program and its maker's team.
    fn signature(&mut self, b: &Ends, at: u64) {
        let mut read = || -> Option<()> {
            if b.u32(at, Big)? != 0xfade_0cc0 {
                return None;
            }
            for n in 0..u64::from(b.u32(at + 8, Big)?.min(32)) {
                let blob = at + u64::from(b.u32(at + 12 + n * 8 + 4, Big)?);
                if b.u32(blob, Big)? != 0xfade_0c02 {
                    continue;
                }
                let name = u64::from(b.u32(blob + 20, Big)?);
                self.identifier = b.text(blob + name, 256)?;
                if b.u32(blob + 8, Big)? >= 0x2_0200 {
                    let team = u64::from(b.u32(blob + 48, Big)?);
                    self.team = (team != 0).then(|| b.text(blob + team, 64)).flatten();
                }
                return Some(());
            }
            None
        };
        read();
    }

    fn what(&self) -> Said {
        said(match self.kind {
            1 => "Compiled part of a program, not linked yet",
            2 => "Program",
            4 => "Memory of a program that crashed",
            6 | 9 => "Shared library",
            8 => "Plug-in",
            10 => "Debug names of a program",
            11 => "Kernel extension",
            _ => "Program file",
        })
    }
}
