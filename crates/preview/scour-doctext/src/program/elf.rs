//! A Linux, Android or BSD program, library, module or object (`.so`, `.ko`,
//! `.o`, and what has no extension at all): the machine it runs on, what it
//! needs, and what it says of itself.

use scour_flow::{Flow, Said};

use super::{count, machine, names, title};
use crate::build::Builder;
use crate::ends::{Ends, Order};
use crate::facts::{Facts, hex, said};

const MOST: usize = 65_536;

struct Section {
    name: String,
    kind: u32,
    at: u64,
    size: u64,
    link: u32,
}

struct Elf<'a> {
    b: Ends<'a>,
    wide: bool,
    order: Order,
    kind: u16,
    sections: Vec<Section>,
    /// Kind, place in the file, where loaded, size.
    segments: Vec<(u32, u64, u64, u64)>,
}

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    let elf = Elf::read(*b).ok_or("cut short")?;
    let needs = elf.dynamic();
    let get = |tag: u64| -> Vec<String> {
        needs
            .iter()
            .filter(|(t, _)| *t == tag)
            .map(|(_, v)| v.clone())
            .collect()
    };
    let module = elf.module();
    let tell = |key: &str| {
        module
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut out = Builder::default();
    let own_name = get(14).into_iter().next().unwrap_or_else(|| tell("name"));
    title(&mut out, &own_name, &elf.what(!module.is_empty()));

    let mut f = Facts::default();
    f.put("About", tell("description"));
    f.put("Version", tell("version"));
    f.put("Made by", tell("author"));
    f.put("License", tell("license"));
    f.put("Runs on", elf.machine());
    f.put("System", elf.system());
    f.put("For the kernel", tell("vermagic"));
    f.put("Needs modules", tell("depends").replace(',', "\n"));
    if let Some(loader) = elf.loader() {
        f.put("Started by", loader);
    } else if matches!(elf.kind, 2 | 3) && needs.is_empty() {
        f.put("Libraries", said("none: all it needs is inside it"));
    }
    f.put("Looks for libraries in", {
        let mut paths = get(29);
        paths.extend(get(15));
        paths.join("\n").replace(':', "\n")
    });
    f.put("Built with", elf.compiler());
    f.put("Build number", elf.build_id());
    let (offered, functions) = elf.offered();
    count(&mut f, "Names offered", offered);
    if elf.kind != 1 {
        let kept = elf.sections.iter().any(|s| s.kind == 2);
        let debug = elf.sections.iter().any(|s| s.name.starts_with(".debug_"));
        if !elf.sections.is_empty() {
            f.put(
                "Debug names",
                said(match (debug, kept) {
                    (true, _) => "all of them, with their source lines",
                    (_, true) => "names only",
                    _ => "taken out",
                }),
            );
        }
    }
    f.draw(&mut out);
    names(&mut out, "Libraries it uses", "Library", &get(1));
    names(&mut out, "Names it offers", "Name", &functions);
    Ok(out.finish())
}

impl<'a> Elf<'a> {
    fn read(b: Ends<'a>) -> Option<Elf<'a>> {
        let wide = b.u8(4)? == 2;
        let order = if b.u8(5)? == 2 {
            Order::Big
        } else {
            Order::Little
        };
        let mut elf = Elf {
            b,
            wide,
            order,
            kind: b.u16(16, order)?,
            sections: Vec::new(),
            segments: Vec::new(),
        };
        let (at, sections_at) = if wide {
            (b.u64(32, order)?, b.u64(40, order)?)
        } else {
            (u64::from(b.u32(28, order)?), u64::from(b.u32(32, order)?))
        };
        let e = if wide { 54 } else { 42 };
        let sizes: Vec<u64> = (0..5)
            .map_while(|n| b.u16(e + n * 2, order).map(u64::from))
            .collect();
        let &[size, count, section_size, section_count, names] = &sizes[..] else {
            return None;
        };
        elf.segments = (0..count)
            .map_while(|n| {
                let p = at.checked_add(n * size)?;
                Some(if wide {
                    (
                        b.u32(p, order)?,
                        b.u64(p + 8, order)?,
                        b.u64(p + 16, order)?,
                        b.u64(p + 32, order)?,
                    )
                } else {
                    (
                        b.u32(p, order)?,
                        u64::from(b.u32(p + 4, order)?),
                        u64::from(b.u32(p + 8, order)?),
                        u64::from(b.u32(p + 16, order)?),
                    )
                })
            })
            .collect();
        let raw: Vec<(u32, Section)> = (0..section_count)
            .map_while(|n| {
                let s = sections_at.checked_add(n * section_size)?;
                let word = |at: u64| elf.word(s + at);
                let (at, size, link) = if wide {
                    (word(24)?, word(32)?, b.u32(s + 40, order)?)
                } else {
                    (word(16)?, word(20)?, b.u32(s + 24, order)?)
                };
                Some((
                    b.u32(s, order)?,
                    Section {
                        name: String::new(),
                        kind: b.u32(s + 4, order)?,
                        at,
                        size,
                        link,
                    },
                ))
            })
            .collect();
        let table = raw.get(names as usize).map_or(0, |(_, s)| s.at);
        elf.sections = raw
            .into_iter()
            .map(|(name, s)| Section {
                name: b
                    .text(table.saturating_add(u64::from(name)), 128)
                    .unwrap_or_default(),
                ..s
            })
            .collect();
        Some(elf)
    }

    /// A number as wide as the machine's.
    fn word(&self, at: u64) -> Option<u64> {
        if self.wide {
            self.b.u64(at, self.order)
        } else {
            self.b.u32(at, self.order).map(u64::from)
        }
    }

    fn section(&self, name: &str) -> Option<&'a [u8]> {
        let s = self.sections.iter().find(|s| s.name == name)?;
        self.b.get(s.at, usize::try_from(s.size).ok()?)
    }

    /// Where in the file what is loaded at `place` is kept.
    fn place(&self, place: u64) -> Option<u64> {
        self.segments
            .iter()
            .find(|&&(kind, _, at, size)| kind == 1 && place >= at && place - at < size)
            .and_then(|&(_, from, at, _)| from.checked_add(place - at))
    }

    fn what(&self, module: bool) -> Said {
        said(match self.kind {
            1 if module => "Linux kernel module",
            1 => "Compiled part of a program, not linked yet",
            2 => "Program",
            3 if self.loader().is_some() => "Program",
            3 => "Shared library",
            4 => "Memory of a program that crashed",
            _ => "Program file",
        })
    }

    fn machine(&self) -> Said {
        machine(match self.b.u16(18, self.order).unwrap_or(0) {
            3 => "x86",
            62 => "x86_64",
            40 => "arm",
            183 => "arm64",
            243 if self.wide => "RISC-V 64",
            243 => "RISC-V 32",
            8 => "MIPS",
            20 => "PowerPC",
            21 => "PowerPC 64",
            22 => "IBM Z",
            43 => "SPARC 64",
            258 => "LoongArch 64",
            247 => "BPF",
            94 => "Xtensa",
            83 => "AVR",
            _ => "?",
        })
    }

    fn system(&self) -> &'static str {
        if self
            .sections
            .iter()
            .any(|s| s.name == ".note.android.ident")
        {
            return "Android";
        }
        match self.b.u8(7).unwrap_or(0) {
            2 => "NetBSD",
            3 => "Linux",
            6 => "Solaris",
            9 => "FreeBSD",
            12 => "OpenBSD",
            _ => match self.loader() {
                Some(l) if l.contains("linux") || l.contains("musl") => "Linux",
                Some(l) if l.starts_with("/system/bin/") => "Android",
                _ => "",
            },
        }
    }

    /// The program that loads it with its libraries.
    fn loader(&self) -> Option<String> {
        let &(_, at, ..) = self.segments.iter().find(|s| s.0 == 3)?;
        self.b.text(at, 256)
    }

    /// The names its loader reads: tag 1 what it needs, 14 its own name, 15
    /// and 29 where to look.
    fn dynamic(&self) -> Vec<(u64, String)> {
        let Some(&(_, at, _, size)) = self.segments.iter().find(|s| s.0 == 2) else {
            return Vec::new();
        };
        let step = if self.wide { 16 } else { 8 };
        let entries: Vec<(u64, u64)> = (0..(size / step).min(MOST as u64))
            .map_while(|n| {
                let e = at.checked_add(n * step)?;
                Some((self.word(e)?, self.word(e + step / 2)?))
            })
            .take_while(|e| e.0 != 0)
            .collect();
        let Some(names) = entries
            .iter()
            .find(|e| e.0 == 5)
            .and_then(|e| self.place(e.1))
        else {
            return Vec::new();
        };
        entries
            .iter()
            .filter(|e| matches!(e.0, 1 | 14 | 15 | 29))
            .filter_map(|&(tag, at)| Some((tag, self.b.text(names.checked_add(at)?, 1024)?)))
            .collect()
    }

    /// What a kernel module says of itself: `license=GPL`, ….
    fn module(&self) -> Vec<(String, String)> {
        self.section(".modinfo")
            .unwrap_or_default()
            .split(|&c| c == 0)
            .filter_map(|line| {
                let line = String::from_utf8_lossy(line);
                let (k, v) = line.split_once('=')?;
                Some((k.to_owned(), v.to_owned()))
            })
            .collect()
    }

    fn compiler(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for line in self
            .section(".comment")
            .unwrap_or_default()
            .split(|&c| c == 0)
        {
            let line = String::from_utf8_lossy(line).trim().to_owned();
            if !line.is_empty() && !out.contains(&line) && out.len() < 4 {
                out.push(line);
            }
        }
        out.join("\n")
    }

    fn build_id(&self) -> String {
        self.section(".note.gnu.build-id")
            .and_then(|n| n.get(16..))
            .map(|id| hex(id, "").to_lowercase())
            .unwrap_or_default()
    }

    /// The names it gives others, of those its loader can find.
    fn offered(&self) -> (usize, Vec<String>) {
        let Some(table) = self.sections.iter().find(|s| s.kind == 11) else {
            return (0, Vec::new());
        };
        let Some(names) = self.sections.get(table.link as usize).map(|s| s.at) else {
            return (0, Vec::new());
        };
        let step: u64 = if self.wide { 24 } else { 16 };
        let mut n = 0;
        let mut out = Vec::new();
        for i in 1..(table.size / step).min(MOST as u64) {
            let s = table.at.saturating_add(i * step);
            let (info, section) = if self.wide {
                (self.b.u8(s + 4), self.b.u16(s + 6, self.order))
            } else {
                (self.b.u8(s + 12), self.b.u16(s + 14, self.order))
            };
            let (Some(info), Some(section), Some(name)) =
                (info, section, self.b.u32(s, self.order))
            else {
                break;
            };
            // Kept here, and seen from outside.
            if section == 0 || !matches!(info >> 4, 1 | 2) {
                continue;
            }
            n += 1;
            if out.len() < scour_flow::MOST_ROWS
                && let Some(name) = self.b.text(names.saturating_add(u64::from(name)), 256)
                && !name.is_empty()
            {
                out.push(name);
            }
        }
        (n, out)
    }
}
