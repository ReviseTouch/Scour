//! A Windows installer (`.msi`): the product it installs, and its files. Its
//! streams are a database's tables, their names packed two letters to one,
//! every text a number into a pool the tables share.

use std::collections::HashMap;

use scour_flow::Align;

use super::File;
use crate::build::Builder;
use crate::facts::{Facts, listed, said};
use crate::program;

const MOST: usize = 32 << 20;
const MOST_ROWS: usize = 50_000;
const LETTERS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._";
/// What stands before a table's name.
const TABLE: char = '\u{4840}';

/// A stream's name as it was before it was packed.
fn unpacked(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let n = c as u32;
        match n {
            0x3800..0x4800 => {
                let n = n - 0x3800;
                out.push(char::from(LETTERS[(n & 63) as usize]));
                out.push(char::from(LETTERS[(n >> 6) as usize]));
            }
            0x4800..0x4840 => out.push(char::from(LETTERS[(n - 0x4800) as usize])),
            _ => out.push(c),
        }
    }
    out
}

pub(super) fn is(file: &File) -> bool {
    file.entries()
        .iter()
        .any(|e| e.name.starts_with(TABLE) && unpacked(&e.name).ends_with("_StringPool"))
}

/// A cell: a number, or a text's number in the pool.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Short,
    Long,
}

struct Tables<'a, 'b> {
    file: &'a mut File<'b>,
    /// Each stream's place among the entries, by its name unpacked.
    named: HashMap<String, usize>,
    texts: Vec<String>,
    /// Bytes a text's number takes: three once there are 65,536 of them.
    wide: usize,
}

impl Tables<'_, '_> {
    fn stream(&mut self, name: &str) -> Vec<u8> {
        let Some(&n) = self.named.get(name) else {
            return Vec::new();
        };
        let entry = self.file.entries()[n].clone();
        self.file.read(&entry, MOST)
    }

    fn pool(&mut self) {
        let pool = self.stream(&format!("{TABLE}_StringPool"));
        let data = self.stream(&format!("{TABLE}_StringData"));
        let pairs: Vec<(usize, usize)> = pool
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                let n = |a, b| usize::from(u16::from_le_bytes([a, b]));
                (n(b[0], b[1]), n(b[2], b[3]))
            })
            .collect();
        let Some(&(page, high)) = pairs.first() else {
            return;
        };
        self.wide = if high & 0x8000 != 0 { 3 } else { 2 };
        let (mut at, mut n) = (0usize, 1);
        self.texts.push(String::new());
        while let Some(&(len, used)) = pairs.get(n) {
            n += 1;
            let len = match (len, pairs.get(n)) {
                // A length past 65,535 is written over the next pair.
                (0, Some(&(low, high))) if used > 0 => {
                    n += 1;
                    high << 16 | low
                }
                _ => len,
            };
            let bytes = data.get(at..at.saturating_add(len)).unwrap_or_default();
            at += len;
            self.texts.push(match (std::str::from_utf8(bytes), page) {
                (Ok(s), _) => s.to_owned(),
                (Err(_), 1252) => scour_extract::cp1252_decode(bytes),
                (Err(_), _) => scour_extract::cp1254_decode(bytes),
            });
        }
    }

    fn text(&self, n: u32) -> String {
        self.texts.get(n as usize).cloned().unwrap_or_default()
    }

    /// A table's rows: kept a column at a time.
    fn rows(&mut self, table: &str, columns: &[Kind]) -> Vec<Vec<u32>> {
        let b = self.stream(&format!("{TABLE}{table}"));
        let widths: Vec<usize> = columns
            .iter()
            .map(|k| match k {
                Kind::Text => self.wide,
                Kind::Short => 2,
                Kind::Long => 4,
            })
            .collect();
        let rows = b.len() / widths.iter().sum::<usize>().max(1);
        (0..rows.min(MOST_ROWS))
            .map(|row| {
                let mut start = 0;
                widths
                    .iter()
                    .zip(columns)
                    .map(|(&w, kind)| {
                        let at = start + row * w;
                        start += rows * w;
                        let mut n = [0u8; 4];
                        n[..w].copy_from_slice(&b[at..at + w]);
                        let n = u32::from_le_bytes(n);
                        // A number's sign is turned over, so nothing is 0.
                        match kind {
                            Kind::Text => n,
                            Kind::Short => n ^ 0x8000,
                            Kind::Long => n ^ 0x8000_0000,
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// A table's columns by name, as the table of all columns has them.
    fn columns(&mut self, table: &str) -> Vec<(String, Kind)> {
        let all = self.rows(
            "_Columns",
            &[Kind::Text, Kind::Short, Kind::Text, Kind::Short],
        );
        let mut out: Vec<(u32, String, Kind)> = all
            .iter()
            .filter(|r| self.text(r[0]) == table)
            .map(|r| {
                let kind = match r[3] {
                    t if t & 0x0800 != 0 => Kind::Text,
                    t if t & 0xff <= 2 => Kind::Short,
                    _ => Kind::Long,
                };
                (r[1], self.text(r[2]), kind)
            })
            .collect();
        out.sort_by_key(|c| c.0);
        out.into_iter()
            .map(|(_, name, kind)| (name, kind))
            .collect()
    }

    fn properties(&mut self) -> HashMap<String, String> {
        self.rows("Property", &[Kind::Text, Kind::Text])
            .iter()
            .map(|r| (self.text(r[0]), self.text(r[1])))
            .collect()
    }

    /// The files it installs: name, size, version.
    fn files(&mut self) -> Vec<Vec<String>> {
        let columns = self.columns("File");
        let kinds: Vec<Kind> = columns.iter().map(|c| c.1).collect();
        let place = |name: &str| columns.iter().position(|c| c.0 == name);
        let (Some(name), Some(size)) = (place("FileName"), place("FileSize")) else {
            return Vec::new();
        };
        let version = place("Version");
        let mut out: Vec<Vec<String>> = self
            .rows("File", &kinds)
            .iter()
            .map(|r| {
                // The short name Windows once needed, then the whole one.
                let name = self.text(r[name]);
                let name = name.rsplit('|').next().unwrap_or_default().to_owned();
                let version = version.map(|v| self.text(r[v])).unwrap_or_default();
                vec![name, scour_extract::size(u64::from(r[size])), version]
            })
            .collect();
        out.sort_by_key(|r| r[0].to_lowercase());
        out
    }

    /// The picture it is listed with once installed.
    fn picture(&mut self) -> Option<(Vec<u8>, u32, u32)> {
        let mut icons: Vec<String> = self
            .named
            .keys()
            .filter(|n| n.starts_with("Icon."))
            .cloned()
            .collect();
        icons.sort();
        icons
            .into_iter()
            .take(8)
            .find_map(|n| program::icon::of_file(&self.stream(&n)))
    }
}

pub(super) fn draw(file: &mut File, out: &mut Builder) {
    let named = file
        .entries()
        .iter()
        .enumerate()
        .map(|(n, e)| (unpacked(&e.name), n))
        .collect();
    let summary = file
        .stream("\u{5}SummaryInformation", MOST)
        .unwrap_or_default();
    let mut t = Tables {
        file,
        named,
        texts: Vec::new(),
        wide: 2,
    };
    t.pool();
    let mut said_of = t.properties();
    let mut of = |name: &str| said_of.remove(name).unwrap_or_default();
    if let Some((data, w, h)) = t.picture() {
        out.picture(&data, Some(crate::raw::fitted(w, h)));
    }
    program::title(out, &of("ProductName"), &said("Windows installer"));
    let mut f = Facts::default();
    f.put("Version", of("ProductVersion"));
    f.put("Made by", of("Manufacturer"));
    f.put("About", of("ARPCOMMENTS"));
    f.put("Web", of("ARPURLINFOABOUT"));
    if let Some(machine) = machine(&summary) {
        f.put("Runs on", program::machine(machine));
    }
    f.put("Identifier", of("ProductCode"));
    let files = t.files();
    program::count(&mut f, "Files", files.len());
    f.draw(out);
    if !files.is_empty() {
        out.part("Files it installs");
        let aligns = vec![Align::Left, Align::Right, Align::Left];
        listed(out, &["Name", "Size", "Version"], aligns, &files);
    }
}

/// The processor it is for: before the languages, `x64;1033`.
fn machine(summary: &[u8]) -> Option<&'static str> {
    let (30, value) = scour_extract::compound::property(summary, 7)? else {
        return None;
    };
    let text = String::from_utf8_lossy(value.get(4..value.len().min(64))?).into_owned();
    match text.split([';', '\0']).next()? {
        "x64" | "AMD64" => Some("x86_64"),
        "Arm64" => Some("arm64"),
        "Intel" => Some("x86"),
        _ => None,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// `name` packed as an installer packs it.
    pub(in crate::compound) fn packed(name: &str, table: bool) -> String {
        let place = |c: u8| LETTERS.iter().position(|&l| l == c).unwrap() as u32;
        let mut out = String::new();
        if table {
            out.push(TABLE);
        }
        for pair in name.as_bytes().chunks(2) {
            let n = match *pair {
                [a, b] => 0x3800 + place(a) + (place(b) << 6),
                _ => 0x4800 + place(pair[0]),
            };
            out.push(char::from_u32(n).unwrap());
        }
        out
    }

    #[test]
    fn names_are_unpacked() {
        for name in ["_StringPool", "Property", "File", "Icon.app.ico"] {
            assert_eq!(unpacked(&packed(name, false)), name);
        }
        assert_eq!(
            unpacked("\u{5}SummaryInformation"),
            "\u{5}SummaryInformation"
        );
    }
}
