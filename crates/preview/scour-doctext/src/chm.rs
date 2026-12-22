//! Compiled HTML Help (CHM) as a flow: its title, then its topics in the
//! order its table of contents lists them, each drawn as a page is
//! (`crate::html`), with the pictures the file holds; a rule between topics.
//! The file is Microsoft's ITSS store — a directory of names in chunks, and
//! content most of which is LZX-compressed (`crate::lzx`) — both read here.

use std::collections::{HashMap, HashSet};

use scour_flow::Flow;

use crate::build::Builder;
use crate::epub::{folder, join};
use crate::lzx::Lzx;

const MOST_TOPICS: usize = 2_000;
/// Decompressed content at most, and a topic or a picture at most.
const MOST_CONTENT: u64 = 256 << 20;
const MOST_FILE: u64 = 16 << 20;
const MOST_CHUNKS: usize = 1 << 16;

const CONTENT: &str = "::dataspace/storage/mscompressed/content";
const CONTROL: &str = "::dataspace/storage/mscompressed/controldata";
const RESET_TABLE: &str = "::dataspace/storage/mscompressed/transform/{7fc28940-9d31-11d0-9b27-00a0c91e9c7c}/instancedata/resettable";

/// The help file in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let mut chm = Chm::open(bytes)?;
    let system = chm
        .read("/#SYSTEM")
        .map(|s| System::read(&s))
        .unwrap_or_default();
    let lcid = system.lcid.or(chm.lcid).unwrap_or(0x0409);
    let mut b = Builder::default();
    if let Some(title) = system
        .title
        .as_deref()
        .map(|t| decode(t, lcid))
        .filter(|t| !t.trim().is_empty())
    {
        b.heading(1);
        b.words(title.trim(), false);
        b.end_heading();
    }
    let topics = chm.topics(&system, lcid);
    let mut drawn = 0;
    for name in topics.iter().take(MOST_TOPICS) {
        if b.full() {
            break;
        }
        let Some(page) = chm.read(name) else {
            continue;
        };
        if drawn > 0 {
            b.rule();
        }
        drawn += 1;
        let here = folder(name);
        let text = decode(&page, lcid);
        crate::html::read(&text, &mut b, &mut |src| {
            if src.starts_with("data:") || src.contains("://") {
                return None;
            }
            chm.read(&join(&here, local(src)?))
        });
    }
    if drawn == 0 {
        return Err("no topic could be read".into());
    }
    Ok(b.finish())
}

/// A name a topic or a picture is linked by, as it lies in this file:
/// `ms-its:` and `mk:@MSITStore:` links into it read past their `::`.
fn local(link: &str) -> Option<&str> {
    let link = link.trim();
    let link = match link.find("::") {
        Some(i) => &link[i + 2..],
        None if link.contains(':') && !link.starts_with('/') => return None,
        None => link,
    };
    let link = link.split(['#', '?']).next().unwrap_or("");
    (!link.is_empty()).then_some(link)
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    section: u64,
    offset: u64,
    length: u64,
}

struct Chm<'a> {
    bytes: &'a [u8],
    content: u64,
    /// Every name, lower-cased, with a leading slash where it has one.
    names: HashMap<String, Entry>,
    /// The names as the directory lists them.
    order: Vec<String>,
    lcid: Option<u32>,
    compressed: Option<Compressed<'a>>,
    /// The compressed section could not be read: not tried again.
    broken: bool,
}

/// The LZX section: its frames' addresses and what has been decoded so far.
struct Compressed<'a> {
    data: &'a [u8],
    lzx: Lzx,
    frames: Vec<u64>,
    frame_len: u64,
    total: u64,
    reset_every: u64,
    next: usize,
    out: Vec<u8>,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// A number written seven bits a byte, the high bit saying another follows.
fn encint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for _ in 0..10 {
        let byte = *b.get(*at)?;
        *at += 1;
        v = (v << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

impl<'a> Chm<'a> {
    fn open(b: &'a [u8]) -> Result<Chm<'a>, String> {
        if b.get(..4) != Some(b"ITSF") {
            return Err("not a compiled help file".into());
        }
        let version = u32_at(b, 4).ok_or("cut short")?;
        let header = u32_at(b, 8).ok_or("cut short")?;
        let lcid = u32_at(b, 0x14);
        let dir = u64_at(b, 0x48).ok_or("cut short")?;
        let dir_len = u64_at(b, 0x50).ok_or("cut short")?;
        let content = if version >= 3 && header >= 0x60 {
            u64_at(b, 0x58).ok_or("cut short")?
        } else {
            dir + dir_len
        };
        let d = usize::try_from(dir).map_err(|_| "no directory")?;
        if b.get(d..d + 4) != Some(b"ITSP") {
            return Err("no directory".into());
        }
        let itsp_len = u32_at(b, d + 8).ok_or("cut short")? as usize;
        let chunk = u32_at(b, d + 0x10).ok_or("cut short")? as usize;
        let chunks = u32_at(b, d + 0x2c).ok_or("cut short")? as usize;
        if chunk < 0x20 {
            return Err("no directory".into());
        }
        let mut names = HashMap::new();
        let mut order = Vec::new();
        for c in 0..chunks.min(MOST_CHUNKS) {
            let start = d + itsp_len + c * chunk;
            let Some(data) = b.get(start..start + chunk) else {
                break;
            };
            if &data[..4] != b"PMGL" {
                continue;
            }
            let free = u32_at(data, 4).unwrap_or(0) as usize;
            let end = chunk.saturating_sub(free);
            let mut at = 0x14;
            while at < end {
                let Some(len) = encint(data, &mut at) else {
                    break;
                };
                let Some(name) = data.get(at..at + len as usize) else {
                    break;
                };
                at += len as usize;
                let (Some(section), Some(offset), Some(length)) = (
                    encint(data, &mut at),
                    encint(data, &mut at),
                    encint(data, &mut at),
                ) else {
                    break;
                };
                let name = String::from_utf8_lossy(name).into_owned();
                names.insert(
                    name.to_lowercase(),
                    Entry {
                        section,
                        offset,
                        length,
                    },
                );
                order.push(name);
            }
        }
        if names.is_empty() {
            return Err("an empty directory".into());
        }
        Ok(Chm {
            bytes: b,
            content,
            names,
            order,
            lcid,
            compressed: None,
            broken: false,
        })
    }

    fn entry(&self, name: &str) -> Option<Entry> {
        let lower = name.to_lowercase();
        let slashed = if lower.starts_with('/') || lower.starts_with("::") {
            lower
        } else {
            format!("/{lower}")
        };
        self.names.get(&slashed).copied()
    }

    /// The file `name`, whole.
    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let e = self.entry(name)?;
        if e.length > MOST_FILE {
            return None;
        }
        match e.section {
            0 => {
                let at = usize::try_from(self.content.checked_add(e.offset)?).ok()?;
                self.bytes
                    .get(at..at + e.length as usize)
                    .map(<[u8]>::to_vec)
            }
            1 => {
                let end = e.offset.checked_add(e.length)?;
                let c = self.compressed()?;
                c.decode_to(end).ok()?;
                c.out
                    .get(e.offset as usize..end as usize)
                    .map(<[u8]>::to_vec)
            }
            _ => None,
        }
    }

    fn compressed(&mut self) -> Option<&mut Compressed<'a>> {
        if self.compressed.is_none() && !self.broken {
            self.compressed = self.open_compressed();
            self.broken = self.compressed.is_none();
        }
        self.compressed.as_mut()
    }

    fn open_compressed(&mut self) -> Option<Compressed<'a>> {
        let raw = |chm: &Chm<'a>, name: &str| -> Option<&'a [u8]> {
            let e = chm.names.get(name)?;
            if e.section != 0 {
                return None;
            }
            let at = usize::try_from(chm.content.checked_add(e.offset)?).ok()?;
            chm.bytes
                .get(at..at.checked_add(usize::try_from(e.length).ok()?)?)
        };
        let control = raw(self, CONTROL)?;
        let table = raw(self, RESET_TABLE)?;
        let data = raw(self, CONTENT)?;
        if control.get(4..8) != Some(b"LZXC") {
            return None;
        }
        let version = u32_at(control, 8)?;
        let (mut reset, mut window) = (
            u64::from(u32_at(control, 12)?),
            u64::from(u32_at(control, 16)?),
        );
        let per_reset = u64::from(u32_at(control, 20).unwrap_or(1).max(1));
        if version == 2 {
            reset *= 0x8000;
            window *= 0x8000;
        }
        if !window.is_power_of_two() || window < 0x8000 {
            return None;
        }
        let blocks = u32_at(table, 4)? as usize;
        let table_at = u32_at(table, 12)? as usize;
        let total = u64_at(table, 16)?;
        let frame_len = u64_at(table, 32)?;
        if frame_len == 0 || total > MOST_CONTENT {
            return None;
        }
        let frames: Vec<u64> = (0..blocks)
            .map_while(|i| u64_at(table, table_at + i * 8))
            .collect();
        // As chmlib counts it: frames between resets.
        let reset_every = (reset / (window / 2) * per_reset).max(1);
        Some(Compressed {
            data,
            lzx: Lzx::new(window.trailing_zeros())?,
            frames,
            frame_len,
            total,
            reset_every,
            next: 0,
            out: Vec::new(),
        })
    }

    /// The topics in the order the table of contents gives them, then the
    /// default one, then every page the file holds that it did not list.
    fn topics(&mut self, system: &System, lcid: u32) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut add = |name: String, out: &mut Vec<String>, chm: &Chm<'_>| {
            if chm.entry(&name).is_some() && seen.insert(name.to_lowercase()) {
                out.push(name);
            }
        };
        let contents = system
            .contents
            .as_deref()
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .or_else(|| {
                self.order
                    .iter()
                    .find(|n| n.to_lowercase().ends_with(".hhc"))
                    .cloned()
            });
        if let Some(hhc) = contents {
            let base = folder(&hhc);
            if let Some(toc) = self.read(&hhc) {
                for link in locals(&decode(&toc, lcid)) {
                    if let Some(l) = local(&link) {
                        add(join(&base, l), &mut out, self);
                    }
                }
            }
        }
        if let Some(d) = system.default.as_deref() {
            let d = String::from_utf8_lossy(d).into_owned();
            if let Some(l) = local(&d) {
                add(join("", l), &mut out, self);
            }
        }
        if out.is_empty() {
            let pages: Vec<String> = self
                .order
                .iter()
                .filter(|n| {
                    let n = n.to_lowercase();
                    n.starts_with('/') && (n.ends_with(".htm") || n.ends_with(".html"))
                })
                .cloned()
                .collect();
            for p in pages {
                add(p.trim_start_matches('/').to_owned(), &mut out, self);
            }
        }
        out
    }
}

impl Compressed<'_> {
    /// Frames decoded until the output reaches `end`.
    fn decode_to(&mut self, end: u64) -> Result<(), String> {
        let end = end.min(self.total);
        while (self.out.len() as u64) < end {
            let i = self.next;
            let start = *self.frames.get(i).ok_or("no such frame")?;
            let stop = self
                .frames
                .get(i + 1)
                .copied()
                .unwrap_or(self.data.len() as u64);
            let input = self
                .data
                .get(start as usize..(stop as usize).min(self.data.len()))
                .ok_or("a frame past the end")?;
            if (i as u64).is_multiple_of(self.reset_every) {
                self.lzx.reset();
            }
            let want = (self.total - i as u64 * self.frame_len).min(self.frame_len) as usize;
            // What a match ran into this frame from the last is already here.
            let done = (self.out.len() as u64).saturating_sub(i as u64 * self.frame_len) as usize;
            self.lzx
                .frame(input, want.saturating_sub(done), &mut self.out)?;
            self.next += 1;
        }
        Ok(())
    }
}

/// What `#SYSTEM` says: the title, the table of contents, the default
/// topic, the language.
#[derive(Default)]
struct System {
    title: Option<Vec<u8>>,
    contents: Option<Vec<u8>>,
    default: Option<Vec<u8>>,
    lcid: Option<u32>,
}

impl System {
    fn read(b: &[u8]) -> System {
        let mut s = System::default();
        let mut at = 4;
        while at + 4 <= b.len() {
            let code = u16::from_le_bytes([b[at], b[at + 1]]);
            let len = usize::from(u16::from_le_bytes([b[at + 2], b[at + 3]]));
            at += 4;
            let Some(data) = b.get(at..at + len) else {
                break;
            };
            at += len;
            let text = || {
                let t = data.split(|&c| c == 0).next().unwrap_or(&[]);
                (!t.is_empty()).then(|| t.to_vec())
            };
            match code {
                0 => s.contents = text(),
                2 => s.default = text(),
                3 => s.title = text(),
                4 => s.lcid = u32_at(data, 0).filter(|l| *l != 0),
                _ => {}
            }
        }
        s
    }
}

/// Every `Local` a table of contents names, in its order.
fn locals(toc: &str) -> Vec<String> {
    let lower = toc.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find("<param") {
        let start = at + i;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        let tag = &toc[start..end];
        let tag_lower = &lower[start..end];
        at = end;
        if attribute(tag, tag_lower, "name").is_some_and(|n| n.eq_ignore_ascii_case("local"))
            && let Some(v) = attribute(tag, tag_lower, "value")
        {
            out.push(v.to_owned());
        }
    }
    out
}

/// An attribute's value in a tag, quoted or not.
fn attribute<'t>(tag: &'t str, lower: &str, name: &str) -> Option<&'t str> {
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = lower[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let value_at = lower.len() - rest.trim_start().len();
        let v = &tag[value_at..];
        return Some(match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        });
    }
    None
}

/// A page's bytes as text: UTF-8 when they are, else the character set the
/// page names, else the code page of the file's language.
fn decode(bytes: &[u8], lcid: u32) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if let Ok(t) = std::str::from_utf8(bytes) {
        return t.to_owned();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let named = head.find("charset=").map(|i| {
        head[i + 8..]
            .trim_start_matches(['"', '\''])
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .next()
            .unwrap_or("")
            .to_owned()
    });
    let charset = named
        .filter(|c| !c.is_empty() && c != "utf-8")
        .unwrap_or_else(|| code_page(lcid).to_owned());
    match mail_parser::decoders::charsets::map::charset_decoder(charset.as_bytes()) {
        Some(d) => d(bytes),
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The code page Windows writes a language's text in.
fn code_page(lcid: u32) -> &'static str {
    match lcid {
        0x0404 | 0x0c04 | 0x1404 => "big5",
        0x0804 | 0x1004 => "gb2312",
        _ => match lcid & 0x3ff {
            0x1f => "windows-1254",
            0x19 | 0x22 | 0x02 | 0x23 | 0x1c => "windows-1251",
            0x05 | 0x15 | 0x0e | 0x1b | 0x24 | 0x1a | 0x18 => "windows-1250",
            0x08 => "windows-1253",
            0x0d => "windows-1255",
            0x01 | 0x29 | 0x20 => "windows-1256",
            0x25..=0x27 => "windows-1257",
            0x2a => "windows-1258",
            0x1e => "windows-874",
            0x11 => "shift_jis",
            0x12 => "euc-kr",
            _ => "windows-1252",
        },
    }
}

#[cfg(test)]
#[path = "chm_tests.rs"]
mod tests;
