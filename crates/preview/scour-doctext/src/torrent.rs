//! A torrent (`.torrent`) as a flow: what it shares — a file or a folder of
//! them, by size — how it is cut into pieces, who tracks it, who made it,
//! and the hash it is known by, with the magnet link that hash makes.
//! Bencode read by hand; version 2's file tree as well as version 1's list.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::facts::{Facts, hex, listed, utc};

const MOST_DEPTH: usize = 64;
const MOST_NODES: usize = 500_000;

#[derive(Debug)]
enum B<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<B<'a>>),
    Dict(Vec<(&'a [u8], B<'a>)>),
}

impl<'a> B<'a> {
    fn get(&self, key: &str) -> Option<&B<'a>> {
        match self {
            B::Dict(d) => d.iter().find(|(k, _)| *k == key.as_bytes()).map(|(_, v)| v),
            _ => None,
        }
    }
    fn int(&self) -> Option<i64> {
        match self {
            B::Int(n) => Some(*n),
            _ => None,
        }
    }
    fn text(&self) -> Option<String> {
        match self {
            B::Bytes(b) => Some(text(b)),
            _ => None,
        }
    }
    fn list(&self) -> &[B<'a>] {
        match self {
            B::List(l) => l,
            _ => &[],
        }
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec())
        .unwrap_or_else(|_| b.iter().map(|&c| scour_extract::cp1252_char(c)).collect())
}

struct Parser<'a> {
    b: &'a [u8],
    at: usize,
    nodes: usize,
    /// Where the `info` dictionary sits: what its hash is taken of.
    info: Option<(usize, usize)>,
}

impl<'a> Parser<'a> {
    fn value(&mut self, depth: usize) -> Result<B<'a>, String> {
        self.nodes += 1;
        if depth > MOST_DEPTH || self.nodes > MOST_NODES {
            return Err("nested past what is read".into());
        }
        let c = *self.b.get(self.at).ok_or("cut short")?;
        match c {
            b'i' => {
                let end = memchr::memchr(b'e', &self.b[self.at..]).ok_or("cut short")? + self.at;
                let n = std::str::from_utf8(&self.b[self.at + 1..end])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or("not a number")?;
                self.at = end + 1;
                Ok(B::Int(n))
            }
            b'l' => {
                self.at += 1;
                let mut items = Vec::new();
                while self.b.get(self.at) != Some(&b'e') {
                    items.push(self.value(depth + 1)?);
                }
                self.at += 1;
                Ok(B::List(items))
            }
            b'd' => {
                self.at += 1;
                let mut items = Vec::new();
                while self.b.get(self.at) != Some(&b'e') {
                    let B::Bytes(key) = self.value(depth + 1)? else {
                        return Err("a key that is not a string".into());
                    };
                    let start = self.at;
                    let v = self.value(depth + 1)?;
                    if depth == 0 && key == b"info" {
                        self.info = Some((start, self.at));
                    }
                    items.push((key, v));
                }
                self.at += 1;
                Ok(B::Dict(items))
            }
            b'0'..=b'9' => {
                let colon = memchr::memchr(b':', &self.b[self.at..]).ok_or("cut short")? + self.at;
                let n: usize = std::str::from_utf8(&self.b[self.at..colon])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or("not a length")?;
                let start = colon + 1;
                let s = self.b.get(start..start + n).ok_or("cut short")?;
                self.at = start + n;
                Ok(B::Bytes(s))
            }
            _ => Err("not bencode".into()),
        }
    }
}

pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    if bytes.first() != Some(&b'd') {
        return Err("not a torrent".into());
    }
    let mut p = Parser {
        b: bytes,
        at: 0,
        nodes: 0,
        info: None,
    };
    let top = p.value(0)?;
    let info = top.get("info").ok_or("no info in it")?;
    let name = info
        .get("name.utf-8")
        .or_else(|| info.get("name"))
        .and_then(B::text)
        .unwrap_or_else(|| "Torrent".into());
    let version = info.get("meta version").and_then(B::int).unwrap_or(1);

    // Its files: version 1's list of paths, or version 2's tree.
    let mut files: Vec<(String, u64)> = Vec::new();
    if let Some(list) = info.get("files") {
        for f in list.list() {
            let path = f
                .get("path.utf-8")
                .or_else(|| f.get("path"))
                .map(|p| {
                    p.list()
                        .iter()
                        .filter_map(B::text)
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let padding = f
                .get("attr")
                .and_then(B::text)
                .is_some_and(|a| a.contains('p'))
                || path.starts_with(".pad/");
            if !padding {
                files.push((path, f.get("length").and_then(B::int).unwrap_or(0) as u64));
            }
        }
    } else if let Some(tree) = info.get("file tree") {
        walk_tree(tree, String::new(), &mut files, 0);
    }
    let single = info.get("length").and_then(B::int).map(|n| n as u64);
    let total: u64 = single.unwrap_or_else(|| files.iter().map(|(_, n)| n).sum());
    if single.is_some() && files.is_empty() {
        files.clear();
    }
    let piece = info.get("piece length").and_then(B::int).unwrap_or(0) as u64;
    let pieces = match info.get("pieces") {
        Some(B::Bytes(p)) => p.len() / 20,
        _ => total.div_ceil(piece.max(1)) as usize,
    };

    let mut b = Builder::default();
    b.heading(2);
    b.words(&name, false);
    b.end_heading();
    let what = if files.is_empty() {
        "one file".to_owned()
    } else if files.len() == 1 {
        "1 file".to_owned()
    } else {
        format!("{} files", scour_mesh::grouped(files.len()))
    };
    b.caption(&format!(
        "Torrent · {what} · {}",
        scour_extract::size(total)
    ));

    let mut f = Facts::default();
    f.put("Name", name.clone());
    f.put(
        "Size",
        format!(
            "{} ({} bytes)",
            scour_extract::size(total),
            scour_mesh::grouped(total as usize)
        ),
    );
    if piece > 0 {
        f.put(
            "Pieces",
            format!(
                "{} of {}",
                scour_mesh::grouped(pieces),
                scour_extract::size(piece)
            ),
        );
    }
    let mut magnet = String::new();
    if let Some((s, e)) = p.info {
        let raw = &bytes[s..e];
        if version >= 2 {
            let h = crate::digest::sha256(raw);
            f.put("Info hash (v2)", hex(&h, "").to_lowercase());
            magnet = format!("magnet:?xt=urn:btmh:1220{}", hex(&h, "").to_lowercase());
        }
        if version == 1 || info.get("pieces").is_some() {
            let h = crate::digest::sha1(raw);
            f.put("Info hash", hex(&h, "").to_lowercase());
            magnet = format!("magnet:?xt=urn:btih:{}", hex(&h, "").to_lowercase());
        }
    }
    if !magnet.is_empty() {
        f.put("Magnet link", format!("{magnet}&dn={}", escaped(&name)));
    }
    let mut trackers: Vec<String> = Vec::new();
    for t in std::iter::once(top.get("announce"))
        .flatten()
        .filter_map(B::text)
        .chain(
            top.get("announce-list")
                .map(B::list)
                .unwrap_or_default()
                .iter()
                .flat_map(B::list)
                .filter_map(B::text),
        )
    {
        if !trackers.contains(&t) {
            trackers.push(t);
        }
    }
    f.put("Trackers", trackers.join("\n"));
    let seeds: Vec<String> = match top.get("url-list") {
        Some(B::List(l)) => l.iter().filter_map(B::text).collect(),
        Some(other) => other.text().into_iter().collect(),
        None => Vec::new(),
    };
    f.put("Web seeds", seeds.join("\n"));
    if info.get("private").and_then(B::int) == Some(1) {
        f.put("Private", "yes: its trackers alone find peers");
    }
    f.put(
        "Created",
        top.get("creation date")
            .and_then(B::int)
            .map(utc)
            .unwrap_or_default(),
    );
    f.put(
        "Created by",
        top.get("created by").and_then(B::text).unwrap_or_default(),
    );
    f.put(
        "Comment",
        top.get("comment").and_then(B::text).unwrap_or_default(),
    );
    f.put(
        "Source",
        info.get("source").and_then(B::text).unwrap_or_default(),
    );
    f.put("Version", version.to_string());
    f.draw(&mut b);

    if !files.is_empty() {
        let rows: Vec<Vec<String>> = files
            .iter()
            .map(|(path, n)| vec![path.clone(), scour_extract::size(*n)])
            .collect();
        listed(
            &mut b,
            &["File", "Size"],
            vec![Align::Left, Align::Right],
            &rows,
        );
    }
    Ok(b.finish())
}

/// Version 2's tree: folders are dictionaries, and a file is the one whose
/// key is empty.
fn walk_tree(node: &B, path: String, files: &mut Vec<(String, u64)>, depth: usize) {
    let B::Dict(items) = node else { return };
    if depth > MOST_DEPTH || files.len() > scour_flow::MOST_ROWS * 4 {
        return;
    }
    for (k, v) in items {
        if k.is_empty() {
            files.push((
                path.clone(),
                v.get("length").and_then(B::int).unwrap_or(0) as u64,
            ));
        } else {
            let p = if path.is_empty() {
                text(k)
            } else {
                format!("{path}/{}", text(k))
            };
            walk_tree(v, p, files, depth + 1);
        }
    }
}

/// A name as a link carries it.
fn escaped(s: &str) -> String {
    s.bytes()
        .map(|c| match c {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(c).to_string()
            }
            b' ' => "+".into(),
            c => format!("%{c:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bstr(s: &str) -> String {
        format!("{}:{s}", s.len())
    }

    #[test]
    fn a_torrent_is_its_files_its_trackers_and_its_hash() {
        let info = format!(
            "d{}l{}{}e{}{}{}i16384e{}{}e",
            bstr("files"),
            format_args!(
                "d{}i1000e{}l{}{}ee",
                bstr("length"),
                bstr("path"),
                bstr("docs"),
                bstr("a.txt")
            ),
            format_args!(
                "d{}i2500e{}l{}ee",
                bstr("length"),
                bstr("path"),
                bstr("b.bin")
            ),
            bstr("name"),
            bstr("Örnek klasör"),
            bstr("piece length"),
            bstr("pieces"),
            format_args!("20:{}", "x".repeat(20)),
        );
        let whole = format!(
            "d{}{}{}ll{}el{}ee{}i1714551153e{}{info}e",
            bstr("announce"),
            bstr("udp://tracker.example:6969"),
            bstr("announce-list"),
            bstr("udp://tracker.example:6969"),
            bstr("https://second.example/announce"),
            bstr("creation date"),
            bstr("info"),
        );
        let flow = flow(whole.as_bytes()).unwrap();
        let t = flow.text();
        assert!(t.contains("Örnek klasör"), "{t}");
        assert!(t.contains("2 files"), "{t}");
        assert!(t.contains("docs/a.txt"), "{t}");
        assert!(t.contains("b.bin"), "{t}");
        assert!(t.contains("https://second.example/announce"), "{t}");
        assert!(t.contains("2024-05-01 08:12:33 UTC"), "{t}");
        let hash = hex(&crate::digest::sha1(info.as_bytes()), "").to_lowercase();
        assert!(t.contains(&hash), "{t}");
        assert!(
            t.contains(&format!(
                "magnet:?xt=urn:btih:{hash}&dn=%C3%96rnek+klas%C3%B6r"
            )),
            "{t}"
        );
    }

    #[test]
    fn what_is_no_torrent_is_refused() {
        assert!(flow(b"hello").is_err());
        assert!(flow(b"d3:fooi1ee").is_err());
        assert!(flow(b"d4:infoli1e").is_err());
    }
}
