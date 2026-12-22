//! A Mac's installer (`.pkg`), which is a XAR archive: its table is XML, and
//! what the installer says is in files of its own, `Distribution` or
//! `PackageInfo`, read where they are at hand.

use std::io::Read as _;

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::{Ends, Order::Big};
use crate::facts::{Facts, said};
use crate::program::title;

const MOST: u64 = 16 << 20;

fn unzipped(b: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(b)
        .take(MOST)
        .read_to_end(&mut out)
        .ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

struct File {
    path: String,
    folder: bool,
    size: u64,
    /// Where its bytes are after the table, and how many.
    at: u64,
    len: usize,
}

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let head = u64::from(b.u16(4, Big)?);
    let packed = b.u64(8, Big)?;
    let table = unzipped(b.get(head, usize::try_from(packed).ok()?)?)?;
    let files = listed(&table);
    let heap = head + packed;
    let part = |name: &str| {
        let f = files
            .iter()
            .find(|f| f.path.rsplit('/').next() == Some(name))?;
        let bytes = b.get(heap.checked_add(f.at)?, f.len)?;
        unzipped(bytes).or_else(|| Some(String::from_utf8_lossy(bytes).into_owned()))
    };
    let whole = part("Distribution").unwrap_or_default();
    let one = part("PackageInfo").unwrap_or_default();
    let name = between(&whole, "<title>", "</title>").unwrap_or_default();
    let installer = !(whole.is_empty() && one.is_empty()) || files.iter().any(|f| f.path == "Bom");
    let mut out = Builder::default();
    let what = if installer {
        said("Mac installer")
    } else {
        said("XAR archive")
    };
    // A title may be a word to look up in the installer's own languages.
    let name = if name.chars().any(|c| c.is_lowercase()) {
        name
    } else {
        ""
    };
    title(&mut out, name, &what);
    let mut f = Facts::default();
    let said_of = |name: &str| value(&one, name).or_else(|| value(after(&whole, "<pkg-ref"), name));
    f.put(
        "Identifier",
        value(&one, "identifier")
            .or_else(|| value(after(&whole, "<pkg-ref"), "id"))
            .unwrap_or_default(),
    );
    f.put("Version", said_of("version").unwrap_or_default());
    f.put(
        "Installs to",
        value(&one, "install-location").unwrap_or_default(),
    );
    if table.contains("<signature") || table.contains("<x-signature") {
        f.put("Signature", said("Signed"));
    }
    f.put(
        "Created",
        between(&table, "<creation-time>", "</creation-time>")
            .unwrap_or_default()
            .replace('T', " "),
    );
    f.draw(&mut out);
    let rows: Vec<Vec<String>> = files
        .iter()
        .filter(|f| !f.folder)
        .map(|f| vec![f.path.clone(), scour_extract::size(f.size)])
        .collect();
    super::files(&mut out, &rows);
    Some(out.finish())
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(from)?;
    Some(rest.split_once(to)?.0.trim())
}

fn after<'a>(text: &'a str, from: &str) -> &'a str {
    text.split_once(from).map_or("", |(_, rest)| rest)
}

/// The first `name="…"` in the text's first tags.
fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let at = text.find(&format!(" {name}=\""))?;
    text[at..].split('"').nth(1).filter(|v| !v.is_empty())
}

/// The files the table lists, a folder's within it.
fn listed(table: &str) -> Vec<File> {
    let mut out = Vec::new();
    let mut open: Vec<File> = Vec::new();
    let mut in_data = false;
    let mut rest = table;
    while let Some((_, tag)) = rest.split_once('<') {
        let Some((tag, after)) = tag.split_once('>') else {
            break;
        };
        rest = after;
        let text = after.split('<').next().unwrap_or("").trim();
        let deep = open.len();
        let number = || text.parse::<u64>().unwrap_or(0);
        match (tag.split_whitespace().next().unwrap_or(""), open.last_mut()) {
            ("file", _) if deep < 64 => open.push(File {
                path: String::new(),
                folder: false,
                size: 0,
                at: 0,
                len: 0,
            }),
            ("/file", _) => {
                if let Some(f) = open.pop() {
                    out.push(f);
                }
                if out.len() >= super::MOST {
                    break;
                }
            }
            ("data", _) => in_data = true,
            ("/data", _) => in_data = false,
            ("name", Some(_)) => {
                let name = text.replace("&amp;", "&");
                let way: Vec<&str> = open
                    .iter()
                    .map(|f| f.path.rsplit('/').next().unwrap_or(""))
                    .collect();
                let folder = way[..way.len() - 1].join("/");
                let path = if folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                };
                if let Some(f) = open.last_mut() {
                    f.path = path;
                }
            }
            ("type", Some(f)) => f.folder = text == "directory",
            ("size", Some(f)) if in_data => f.size = number(),
            ("offset", Some(f)) if in_data => f.at = number(),
            ("length", Some(f)) if in_data => f.len = number() as usize,
            _ => {}
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
