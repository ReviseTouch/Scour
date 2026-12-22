//! The ZIP an XPS is: its parts by name — a part may be cut into pieces —
//! names relative to one another, and the order of the pages.

use std::collections::HashMap;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::Path;

/// The largest part read: a page, a font, a picture.
const MOST_PART: u64 = 256 << 20;

trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

pub(crate) struct Package {
    zip: zip::ZipArchive<Box<dyn Source>>,
    /// Each entry's place, by its name as `normal` makes it.
    names: HashMap<String, usize>,
}

impl Package {
    pub fn open(path: &Path) -> Option<Package> {
        let file = std::fs::File::open(path).ok()?;
        Package::new(Box::new(BufReader::new(file)))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Option<Package> {
        Package::new(Box::new(Cursor::new(bytes)))
    }

    fn new(source: Box<dyn Source>) -> Option<Package> {
        let zip = zip::ZipArchive::new(source).ok()?;
        let names = (0..zip.len())
            .filter_map(|i| zip.name_for_index(i)?.ok().map(|n| (normal(&n), i)))
            .collect();
        Some(Package { zip, names })
    }

    /// The part named `part` — from the package's root, without its first
    /// slash — whole, or put together from its pieces.
    pub fn read(&mut self, part: &str) -> Option<Vec<u8>> {
        let key = normal(part);
        if let Some(&i) = self.names.get(&key) {
            return self.entry(i);
        }
        let mut out = Vec::new();
        for n in 0..4096 {
            let (piece, last) = match self.names.get(&format!("{key}/[{n}].piece")) {
                Some(&i) => (i, false),
                None => (*self.names.get(&format!("{key}/[{n}].last.piece"))?, true),
            };
            out.extend_from_slice(&self.entry(piece)?);
            if last {
                return Some(out);
            }
            if out.len() as u64 > MOST_PART {
                return None;
            }
        }
        None
    }

    fn entry(&mut self, i: usize) -> Option<Vec<u8>> {
        let file = self.zip.by_index(i).ok()?;
        let mut out = Vec::new();
        file.take(MOST_PART + 1).read_to_end(&mut out).ok()?;
        (out.len() as u64 <= MOST_PART).then_some(out)
    }

    /// Every page, in order: its part, and its size if its document says.
    pub fn pages(&mut self, most: usize) -> Vec<(String, Option<(f64, f64)>)> {
        let documents = match self.sequence() {
            Some(seq) => self.references(&seq, "DocumentReference"),
            None => self.ending(".fdoc"),
        };
        let mut pages = Vec::new();
        for doc in documents {
            let Some(text) = self.read(&doc).and_then(|b| text(&b)) else {
                continue;
            };
            let Ok(xml) = roxmltree::Document::parse(&text) else {
                continue;
            };
            for content in xml
                .descendants()
                .filter(|n| n.tag_name().name() == "PageContent")
            {
                let Some(source) = content.attribute("Source") else {
                    continue;
                };
                let number = |name: &str| {
                    content
                        .attribute(name)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                };
                let size = number("Width")
                    .zip(number("Height"))
                    .filter(|(w, h)| *w > 0.0 && *h > 0.0);
                pages.push((resolve(&doc, source), size));
                if pages.len() >= most {
                    return pages;
                }
            }
        }
        pages
    }

    /// The fixed document sequence: where the package's relationships
    /// point, or the one there is.
    fn sequence(&mut self) -> Option<String> {
        let rels = self.read("_rels/.rels").and_then(|b| text(&b));
        let named = rels.as_deref().and_then(|t| {
            let xml = roxmltree::Document::parse(t).ok()?;
            xml.descendants()
                .filter(|n| n.tag_name().name() == "Relationship")
                .find(|n| {
                    n.attribute("Type")
                        .is_some_and(|t| t.ends_with("/fixedrepresentation"))
                })
                .and_then(|n| n.attribute("Target"))
                .map(|t| resolve("", t))
        });
        named
            .filter(|n| self.names.contains_key(&normal(n)))
            .or_else(|| self.ending(".fdseq").into_iter().next())
    }

    /// The parts a sequence's `kind` elements point at, in order.
    fn references(&mut self, part: &str, kind: &str) -> Vec<String> {
        let Some(text) = self.read(part).and_then(|b| text(&b)) else {
            return Vec::new();
        };
        let Ok(xml) = roxmltree::Document::parse(&text) else {
            return Vec::new();
        };
        xml.descendants()
            .filter(|n| n.tag_name().name() == kind)
            .filter_map(|n| n.attribute("Source"))
            .map(|s| resolve(part, s))
            .collect()
    }

    /// The parts whose names end so, in the ZIP's order.
    fn ending(&self, end: &str) -> Vec<String> {
        let mut found: Vec<(usize, String)> = self
            .names
            .iter()
            .filter(|(n, _)| n.ends_with(end))
            .map(|(n, &i)| (i, n.clone()))
            .collect();
        found.sort();
        found.into_iter().map(|(_, n)| n).collect()
    }
}

/// A part's name as it is looked for: no first slash, escapes undone,
/// letters small — part names are compared without case.
fn normal(name: &str) -> String {
    let name = name.strip_prefix('/').unwrap_or(name);
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(a)), Some(Some(b))) = (
                bytes.get(i + 1).map(|&b| hex(b)),
                bytes.get(i + 2).map(|&b| hex(b)),
            )
        {
            out.push((a * 16 + b) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_lowercase()
}

/// `uri` as a part's name, read where `base` lies: from the root when it
/// starts with a slash, else beside `base`. A fragment is kept.
pub(crate) fn resolve(base: &str, uri: &str) -> String {
    let uri = uri.trim();
    let (path, fragment) = match uri.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (uri, None),
    };
    let joined = match path.strip_prefix('/') {
        Some(rooted) => rooted.to_owned(),
        None => {
            let dir = base
                .trim_start_matches('/')
                .rsplit_once('/')
                .map_or("", |(d, _)| d);
            if dir.is_empty() {
                path.to_owned()
            } else {
                format!("{dir}/{path}")
            }
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    let mut out = parts.join("/");
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// A part's text: UTF-16 by its byte-order mark, else UTF-8.
pub(crate) fn text(bytes: &[u8]) -> Option<String> {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                if be {
                    u16::from_be_bytes([p[0], p[1]])
                } else {
                    u16::from_le_bytes([p[0], p[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    Some(match bytes {
        [0xFF, 0xFE, ..] => utf16(false),
        [0xFE, 0xFF, ..] => utf16(true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    })
}
