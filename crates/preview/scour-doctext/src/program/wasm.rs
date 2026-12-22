//! A WebAssembly module (`.wasm`): what it was written in and with, what it
//! asks of the program that runs it, and what it offers.

use scour_flow::{Align, Flow};

use super::{count, title};
use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::{Facts, listed, said};

const MOST: usize = 65_536;

/// Bytes read in order; None once they end.
struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.b.split_first()?;
        self.b = rest;
        Some(*first)
    }

    /// A number seven bits a byte.
    fn number(&mut self) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            out |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }

    fn take(&mut self, n: u64) -> Option<&'a [u8]> {
        let (taken, rest) = self.b.split_at_checked(usize::try_from(n).ok()?)?;
        self.b = rest;
        Some(taken)
    }

    fn name(&mut self) -> Option<String> {
        let n = self.number()?;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

#[derive(Default)]
struct Module {
    name: String,
    producers: Vec<(String, String)>,
    imports: Vec<Vec<String>>,
    exports: Vec<Vec<String>>,
    functions: usize,
    parts: Vec<String>,
}

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    // Layer 1 is a component: modules wrapped with typed interfaces.
    let component = b.get(4, 4).ok_or("cut short")? == [0x0d, 0, 1, 0];
    let mut m = Module::default();
    m.read(b, component);
    let mut out = Builder::default();
    title(
        &mut out,
        &m.name,
        &said(if component {
            "WebAssembly component"
        } else {
            "WebAssembly module"
        }),
    );
    let mut f = Facts::default();
    let by = |key: &str| {
        let all: Vec<&str> = m
            .producers
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect();
        all.join("\n")
    };
    f.put("Written in", by("language"));
    f.put("Built with", by("processed-by"));
    f.put("Toolkit", by("sdk"));
    count(&mut f, "Functions", m.functions);
    f.put("Extra parts", m.parts.join("\n"));
    f.draw(&mut out);
    if !m.exports.is_empty() {
        out.part("What it offers");
        listed(
            &mut out,
            &["Name", "Kind"],
            vec![Align::Left; 2],
            &m.exports,
        );
    }
    if !m.imports.is_empty() {
        out.part("What it asks for");
        let heads = &["From", "Name", "Kind"];
        listed(&mut out, heads, vec![Align::Left; 3], &m.imports);
    }
    Ok(out.finish())
}

impl Module {
    /// Its sections, each by its number and length; one that is not all here
    /// is passed over.
    fn read(&mut self, b: &Ends, component: bool) {
        let mut at = 8u64;
        while let Some(id) = b.u8(at) {
            let mut r = Reader { b: b.after(at + 1) };
            let before = r.b.len();
            let Some(size) = r.number() else { return };
            let start = at + 1 + (before - r.b.len()) as u64;
            if let Some(bytes) = usize::try_from(size).ok().and_then(|n| b.get(start, n)) {
                let mut r = Reader { b: bytes };
                match id {
                    0 => self.custom(&mut r),
                    2 if !component => drop(self.import(&mut r)),
                    3 if !component => self.functions = r.number().unwrap_or(0) as usize,
                    7 if !component => drop(self.export(&mut r)),
                    _ => {}
                }
            }
            let Some(next) = start.checked_add(size) else {
                return;
            };
            at = next;
        }
    }

    fn custom(&mut self, r: &mut Reader) {
        let Some(name) = r.name() else { return };
        match name.as_str() {
            "name" => {
                if r.byte() == Some(0) && r.number().is_some() {
                    self.name = r.name().unwrap_or_default();
                }
            }
            "producers" => drop(self.producers(r)),
            _ if self.parts.len() < 32 && !self.parts.contains(&name) => self.parts.push(name),
            _ => {}
        }
    }

    fn producers(&mut self, r: &mut Reader) -> Option<()> {
        for _ in 0..r.number()?.min(16) {
            let field = r.name()?;
            for _ in 0..r.number()?.min(64) {
                let (name, version) = (r.name()?, r.name()?);
                self.producers
                    .push((field.clone(), format!("{name} {version}").trim().to_owned()));
            }
        }
        Some(())
    }

    fn import(&mut self, r: &mut Reader) -> Option<()> {
        for _ in 0..r.number()?.min(MOST as u64) {
            let (from, name) = (r.name()?, r.name()?);
            let kind = r.byte()?;
            match kind {
                0 => drop(r.number()?),
                1 => {
                    r.byte()?;
                    limits(r)?;
                }
                2 => limits(r)?,
                3 => drop((r.byte()?, r.byte()?)),
                4 => drop((r.byte()?, r.number()?)),
                _ => return None,
            }
            self.imports.push(vec![from, name, kind_of(kind).into()]);
        }
        Some(())
    }

    fn export(&mut self, r: &mut Reader) -> Option<()> {
        for _ in 0..r.number()?.min(MOST as u64) {
            let name = r.name()?;
            let kind = r.byte()?;
            r.number()?;
            self.exports.push(vec![name, kind_of(kind).into()]);
        }
        Some(())
    }
}

fn limits(r: &mut Reader) -> Option<()> {
    let flags = r.byte()?;
    r.number()?;
    if flags & 1 != 0 {
        r.number()?;
    }
    Some(())
}

/// As WebAssembly's own text writes them.
fn kind_of(kind: u8) -> &'static str {
    match kind {
        0 => "func",
        1 => "table",
        2 => "memory",
        3 => "global",
        4 => "tag",
        _ => "?",
    }
}
