//! A Windows program, library or driver (`.exe`, `.dll`, `.sys`, …): its
//! icon, what its maker says of it, the machine it runs on, the libraries it
//! uses and the functions it offers.

use scour_flow::{Flow, Said};

use super::version::strings;
use super::{count, icon, machine, names, title};
use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, said, utc};

/// Resources walked, libraries and functions read, at most.
const MOST: usize = 4096;
const ICON: u32 = 3;
const ICON_GROUP: u32 = 14;
const VERSION: u32 = 16;

struct Section {
    /// Where it sits when loaded, and how much of it.
    at: u32,
    size: u32,
    /// Where its bytes are in the file.
    from: u32,
    held: u32,
}

struct Pe<'a> {
    b: Ends<'a>,
    machine: u16,
    /// `IMAGE_FILE_HEADER`'s flags, and what it runs under.
    flags: u16,
    subsystem: u16,
    made: u32,
    /// The directories' places and sizes, in their fixed order.
    dirs: Vec<(u32, u32)>,
    sections: Vec<Section>,
}

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    let Some(pe) = Pe::read(*b) else {
        return Err("no Windows program".into());
    };
    let resources = pe.resources();
    let told = resources
        .iter()
        .find(|r| r.kind == VERSION)
        .and_then(|r| pe.at(r.at, r.size as usize))
        .map(strings)
        .unwrap_or_default();
    let tell = |key: &str| {
        told.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.trim().to_owned())
            .unwrap_or_default()
    };

    let mut out = Builder::default();
    if let Some((png, w, h)) = pe.icon(&resources) {
        out.picture(&png, Some(crate::raw::fitted(w, h)));
    }
    let name = [tell("FileDescription"), tell("ProductName")]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_default();
    title(&mut out, &name, &pe.what());

    let mut f = Facts::default();
    if tell("ProductName") != name {
        f.put("Product", tell("ProductName"));
    }
    let version = tell("FileVersion");
    f.put("Version", version.clone());
    if tell("ProductVersion") != version {
        f.put("Product version", tell("ProductVersion"));
    }
    f.put("Made by", tell("CompanyName"));
    f.put("Copyright", tell("LegalCopyright"));
    f.put("Comment", tell("Comments"));
    f.put("First named", tell("OriginalFilename"));
    f.put("Runs on", pe.machine());
    if let Some(runtime) = pe.dotnet() {
        f.put("Made with", format!(".NET {runtime}"));
    }
    // A build made to repeat itself writes a hash here, which is no date.
    if (788_918_400..4_102_444_800).contains(&i64::from(pe.made))
        && i64::from(pe.made) <= crate::facts::now()
    {
        f.put("Built", utc(i64::from(pe.made)));
    }
    f.put(
        "Signature",
        if pe.dirs.get(4).is_some_and(|d| d.0 != 0 && d.1 != 0) {
            said("signed by its maker; not checked here")
        } else {
            said("not signed")
        },
    );
    let libraries = pe.libraries();
    let (offered, functions) = pe.functions();
    count(&mut f, "Functions offered", offered);
    f.draw(&mut out);
    names(&mut out, "Libraries it uses", "Library", &libraries);
    names(&mut out, "Functions it offers", "Function", &functions);
    Ok(out.finish())
}

struct Resource {
    kind: u32,
    id: u32,
    at: u32,
    size: u32,
}

impl<'a> Pe<'a> {
    fn read(b: Ends<'a>) -> Option<Pe<'a>> {
        let pe = u64::from(b.u32(0x3c, Little)?);
        if b.get(pe, 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe + 4;
        let optional = coff + 20;
        let wide = match b.u16(optional, Little)? {
            0x10b => false,
            0x20b => true,
            _ => return None,
        };
        let dirs_at = optional + if wide { 112 } else { 96 };
        let dirs = (0..u64::from(b.u32(dirs_at - 4, Little)?.min(16)))
            .map_while(|n| {
                Some((
                    b.u32(dirs_at + n * 8, Little)?,
                    b.u32(dirs_at + n * 8 + 4, Little)?,
                ))
            })
            .collect();
        let table = optional + u64::from(b.u16(coff + 16, Little)?);
        let sections = (0..u64::from(b.u16(coff + 2, Little)?))
            .map_while(|n| {
                let s = table + n * 40;
                Some(Section {
                    size: b.u32(s + 8, Little)?,
                    at: b.u32(s + 12, Little)?,
                    held: b.u32(s + 16, Little)?,
                    from: b.u32(s + 20, Little)?,
                })
            })
            .collect();
        Some(Pe {
            b,
            machine: b.u16(coff, Little)?,
            made: b.u32(coff + 4, Little)?,
            flags: b.u16(coff + 18, Little)?,
            subsystem: b.u16(optional + 68, Little)?,
            dirs,
            sections,
        })
    }

    /// Where in the file what is loaded at `rva` is kept.
    fn place(&self, rva: u32) -> Option<u64> {
        let s = self
            .sections
            .iter()
            .find(|s| rva >= s.at && rva - s.at < s.size.max(s.held))?;
        (rva - s.at < s.held).then(|| u64::from(s.from) + u64::from(rva - s.at))
    }

    fn at(&self, rva: u32, n: usize) -> Option<&'a [u8]> {
        self.b.get(self.place(rva)?, n)
    }

    fn u32_at(&self, rva: u32) -> Option<u32> {
        self.b.u32(self.place(rva)?, Little)
    }

    fn text(&self, rva: u32) -> Option<String> {
        self.b.text(self.place(rva)?, 512).filter(|t| !t.is_empty())
    }

    fn what(&self) -> Said {
        said(match (self.flags & 0x2000 != 0, self.subsystem) {
            (_, 1) => "Windows driver",
            (true, _) => "Windows library",
            (_, 2) => "Windows program",
            (_, 3) => "Windows program for the command line",
            (_, 10..=13) => "Program started before the system (UEFI)",
            _ => "Windows program",
        })
    }

    fn machine(&self) -> Said {
        machine(match self.machine {
            0x14c => "x86",
            0x8664 => "x86_64",
            0x1c0 | 0x1c2 | 0x1c4 => "arm",
            0xaa64 => "arm64",
            0x200 => "Itanium",
            0x5064 => "RISC-V 64",
            0x6264 => "LoongArch 64",
            _ => "?",
        })
    }

    /// The runtime a .NET program asks for: `v4.0.30319`.
    fn dotnet(&self) -> Option<String> {
        let (at, size) = *self.dirs.get(14)?;
        if at == 0 || size == 0 {
            return None;
        }
        let metadata = self.u32_at(at.checked_add(8)?)?;
        let len = self.u32_at(metadata.checked_add(12)?)?.min(64) as usize;
        let name = self.at(metadata.checked_add(16)?, len)?;
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Some(String::from_utf8_lossy(&name[..end]).into_owned())
    }

    /// Kinds, then names or numbers, then languages: three levels down.
    fn resources(&self) -> Vec<Resource> {
        let mut out = Vec::new();
        let Some(&(root, size)) = self.dirs.get(2).filter(|d| d.0 != 0) else {
            return out;
        };
        let entries = |dir: u32| -> Vec<(u32, u32)> {
            let base = root.saturating_add(dir);
            let n = |at: u32| {
                self.at(base.saturating_add(at), 2)
                    .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])))
            };
            (0..(n(12) + n(14)).min(MOST as u32))
                .map_while(|i| {
                    let e = base.checked_add(16 + i * 8)?;
                    Some((self.u32_at(e)?, self.u32_at(e + 4)?))
                })
                .collect()
        };
        let below = |to: u32| (to & 0x8000_0000 != 0).then_some(to & 0x7fff_ffff);
        for (kind, to) in entries(0) {
            if !matches!(kind, ICON | ICON_GROUP | VERSION) {
                continue;
            }
            for (id, to) in below(to).map(&entries).unwrap_or_default() {
                // Its first language is as good as any other for a picture.
                let leaf = match below(to) {
                    Some(dir) => entries(dir).first().map(|e| e.1),
                    None => Some(to),
                };
                let Some(leaf) = leaf.filter(|&l| l < size) else {
                    continue;
                };
                let leaf = root.saturating_add(leaf);
                if let (Some(at), Some(size)) = (self.u32_at(leaf), self.u32_at(leaf + 4)) {
                    out.push(Resource { kind, id, at, size });
                }
                if out.len() >= MOST {
                    return out;
                }
            }
        }
        out
    }

    /// The first group's largest picture: what Windows shows for the file.
    fn icon(&self, resources: &[Resource]) -> Option<(Vec<u8>, u32, u32)> {
        let group = resources.iter().find(|r| r.kind == ICON_GROUP)?;
        let dir = self.at(group.at, group.size as usize)?;
        let mut held: Vec<(u32, u16, u32)> = dir
            .get(6..)?
            .as_chunks::<14>()
            .0
            .iter()
            .map(|e| {
                // A side of 256 does not fit its byte, and is written 0.
                let side = if e[0] == 0 { 256 } else { u32::from(e[0]) };
                let bits = u16::from_le_bytes([e[6], e[7]]);
                (side, bits, u32::from(u16::from_le_bytes([e[12], e[13]])))
            })
            .collect();
        held.sort_by_key(|&(side, bits, _)| std::cmp::Reverse((side, bits)));
        held.iter().find_map(|&(_, _, id)| {
            let r = resources.iter().find(|r| r.kind == ICON && r.id == id)?;
            icon::png(self.at(r.at, r.size as usize)?)
        })
    }

    fn libraries(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        // The table loaded at the start, and the one loaded when needed.
        for (dir, step, name_at) in [(1, 20, 12), (13, 32, 4)] {
            let Some(&(at, _)) = self.dirs.get(dir).filter(|d| d.0 != 0) else {
                continue;
            };
            for n in 0..MOST as u32 {
                let Some(name) = at
                    .checked_add(n * step + name_at)
                    .and_then(|e| self.u32_at(e))
                    .filter(|&n| n != 0)
                    .and_then(|n| self.text(n))
                else {
                    break;
                };
                if !out.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
                    out.push(name);
                }
            }
        }
        out.sort_by_key(|n| n.to_lowercase());
        out
    }

    /// How many it offers, and the names of those that have one.
    fn functions(&self) -> (usize, Vec<String>) {
        let read = || {
            let &(at, _) = self.dirs.first().filter(|d| d.0 != 0)?;
            let count = self.u32_at(at.checked_add(20)?)? as usize;
            let named = self.u32_at(at.checked_add(24)?)?;
            let table = self.u32_at(at.checked_add(32)?)?;
            let names = (0..named.min(MOST as u32))
                .map_while(|n| self.text(self.u32_at(table.checked_add(n * 4)?)?))
                .collect();
            Some((count.min(1 << 20), names))
        };
        read().unwrap_or_default()
    }
}
