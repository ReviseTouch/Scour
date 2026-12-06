//! A property list — Apple's settings, an app's `Info.plist`, a `.webloc` —
//! as a sheet: each key under the one that holds it, its kind and its value.
//! The binary form (`bplist00`) read by its offset table, the XML one by its
//! tags; one signed inside a profile is read from the XML it carries.

use quick_xml::{Reader, XmlVersion};
use quick_xml::events::Event;
use scour_flow::{Block, Flow, GridCell, GridRow};

/// Values read at most, and how deep one goes inside another.
const MOST_VALUES: usize = 100_000;
const MOST_DEPTH: usize = 48;
/// Bytes of a data value shown, as hexadecimal.
const DATA_SHOWN: usize = 24;

#[derive(Debug)]
enum Value {
    Dict(Vec<(String, Value)>),
    Array(Vec<Value>),
    Str(String),
    Int(i128),
    Real(f64),
    Bool(bool),
    /// Seconds since 2001-01-01.
    Date(f64),
    Data(Vec<u8>),
    Uid(u64),
    Null,
}

/// The list in `bytes`.
pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    let (value, kind) = if bytes.starts_with(b"bplist00") {
        (binary(bytes)?, "Binary property list")
    } else {
        // A profile is signed: the list is the XML inside the signature.
        let start = memchr::memmem::find(bytes, b"<?xml")
            .or_else(|| memchr::memmem::find(bytes, b"<plist"))
            .ok_or("not a property list")?;
        let end = memchr::memmem::rfind(bytes, b"</plist>").map_or(bytes.len(), |e| e + 8);
        let text = std::str::from_utf8(bytes.get(start..end).ok_or("not a property list")?)
            .map_err(|_| "not UTF-8")?;
        (xml(text)?, "Property list")
    };
    let mut rows = Vec::new();
    let mut cut = false;
    match &value {
        Value::Dict(items) => {
            for (k, v) in items {
                rows_of(k, v, 0, &mut rows, &mut cut);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                rows_of(&(i + 1).to_string(), v, 0, &mut rows, &mut cut);
            }
        }
        other => rows_of("", other, 0, &mut rows, &mut cut),
    }
    let name = format!("{kind} · {}", counted(&value));
    let key_width = scour_extract::width_of(&rows, 0, 14, 48);
    Ok(Flow {
        blocks: vec![Block::Sheet(scour_extract::sheet(
            name,
            &["Key", "Kind", "Value"],
            vec![key_width, 7.0, 40.0],
            rows,
            cut,
        ))],
        cut: false,
    }
    .bounded())
}

fn counted(v: &Value) -> String {
    match v {
        Value::Dict(d) if d.len() == 1 => "1 key".into(),
        Value::Dict(d) => format!("{} keys", scour_mesh::grouped(d.len())),
        Value::Array(a) if a.len() == 1 => "1 item".into(),
        Value::Array(a) => format!("{} items", scour_mesh::grouped(a.len())),
        _ => "1 value".into(),
    }
}

/// A value's row, and those of what it holds below it, indented.
fn rows_of(key: &str, v: &Value, depth: usize, rows: &mut Vec<GridRow>, cut: &mut bool) {
    if rows.len() >= scour_flow::MOST_SHEET_ROWS {
        *cut = true;
        return;
    }
    let (kind, text) = match v {
        Value::Dict(_) => ("Dictionary", counted(v)),
        Value::Array(_) => ("Array", counted(v)),
        Value::Str(s) => ("String", s.clone()),
        Value::Int(n) => ("Number", n.to_string()),
        Value::Real(r) => ("Number", r.to_string()),
        Value::Bool(b) => ("Boolean", if *b { "Yes" } else { "No" }.to_owned()),
        Value::Date(d) => ("Date", crate::facts::utc(*d as i64 + 978_307_200)),
        Value::Data(d) => ("Data", data(d)),
        Value::Uid(u) => ("UID", u.to_string()),
        Value::Null => ("Null", String::new()),
    };
    let holds = matches!(v, Value::Dict(_) | Value::Array(_));
    rows.push(GridRow {
        cells: vec![
            GridCell {
                text: format!("{}{key}", "\u{2003}".repeat(depth)),
                bold: holds,
                ..GridCell::default()
            },
            GridCell {
                text: kind.to_owned(),
                color: Some(crate::build::QUIET),
                ..GridCell::default()
            },
            GridCell {
                text,
                color: holds.then_some(crate::build::QUIET),
                ..GridCell::default()
            },
        ],
    });
    match v {
        Value::Dict(d) => {
            for (k, v) in d {
                rows_of(k, v, depth + 1, rows, cut);
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                rows_of(&(i + 1).to_string(), v, depth + 1, rows, cut);
            }
        }
        _ => {}
    }
}

fn data(d: &[u8]) -> String {
    let shown = crate::facts::hex(&d[..d.len().min(DATA_SHOWN)], " ");
    let more = if d.len() > DATA_SHOWN { " …" } else { "" };
    format!("{} bytes: {shown}{more}", scour_mesh::grouped(d.len()))
}

/// The binary form: a trailer at the end says where the offset table is,
/// how wide its numbers are, and which object is the top one.
fn binary(b: &[u8]) -> Result<Value, String> {
    if b.len() < 40 {
        return Err("too short to be a property list".into());
    }
    let t = &b[b.len() - 32..];
    let off_size = usize::from(t[6]);
    let ref_size = usize::from(t[7]);
    let count = be(&t[8..16]) as usize;
    let top = be(&t[16..24]) as usize;
    let table = be(&t[24..32]) as usize;
    if !(1..=8).contains(&off_size) || !(1..=8).contains(&ref_size) || top >= count {
        return Err("its trailer does not hold together".into());
    }
    let offsets: Vec<usize> = (0..count.min(MOST_VALUES * 4))
        .map(|i| {
            let at = table + i * off_size;
            b.get(at..at + off_size).map_or(usize::MAX, |s| be(s) as usize)
        })
        .collect();
    let mut p = Binary {
        b,
        offsets,
        ref_size,
        read: 0,
    };
    p.object(top, 0)
}

fn be(s: &[u8]) -> u64 {
    s.iter().fold(0u64, |n, &x| (n << 8) | u64::from(x))
}

struct Binary<'a> {
    b: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
    read: usize,
}

impl Binary<'_> {
    fn object(&mut self, index: usize, depth: usize) -> Result<Value, String> {
        self.read += 1;
        if depth > MOST_DEPTH || self.read > MOST_VALUES {
            return Err("nested past what is read".into());
        }
        let at = *self.offsets.get(index).ok_or("an object past the table")?;
        let b = self.b;
        let marker = *b.get(at).ok_or("an object past the end")?;
        let (kind, info) = (marker >> 4, marker & 0x0f);
        let short = || -> Result<&[u8], String> { Err("cut short".into()) };
        Ok(match kind {
            0x0 => match info {
                0x8 => Value::Bool(false),
                0x9 => Value::Bool(true),
                _ => Value::Null,
            },
            0x1 => {
                let n = 1usize << info.min(4);
                let s = b.get(at + 1..at + 1 + n).map_or_else(short, Ok)?;
                Value::Int(if n == 16 {
                    i128::from_be_bytes(s.try_into().map_err(|_| "cut short")?)
                } else if n == 8 {
                    i128::from(be(s) as i64)
                } else {
                    i128::from(be(s))
                })
            }
            0x2 => {
                let n = 1usize << info.min(3);
                let s = b.get(at + 1..at + 1 + n).map_or_else(short, Ok)?;
                Value::Real(match n {
                    4 => f64::from(f32::from_bits(be(s) as u32)),
                    8 => f64::from_bits(be(s)),
                    _ => return Err("a number of an odd width".into()),
                })
            }
            0x3 => {
                let s = b.get(at + 1..at + 9).map_or_else(short, Ok)?;
                Value::Date(f64::from_bits(be(s)))
            }
            0x4..=0x6 => {
                let (n, start) = self.length(at, info)?;
                let width = if kind == 0x6 { 2 } else { 1 };
                let s = b
                    .get(start..start + n * width)
                    .map_or_else(short, Ok)?;
                match kind {
                    0x4 => Value::Data(s.to_vec()),
                    0x5 => Value::Str(s.iter().map(|&c| char::from(c)).collect()),
                    _ => {
                        let units: Vec<u16> = s
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_be_bytes(*c))
                            .collect();
                        Value::Str(String::from_utf16_lossy(&units))
                    }
                }
            }
            0x8 => {
                let s = b
                    .get(at + 1..at + 2 + usize::from(info))
                    .map_or_else(short, Ok)?;
                Value::Uid(be(s))
            }
            0xA | 0xC => {
                let (n, start) = self.length(at, info)?;
                let refs = self.refs(start, n)?;
                let mut items = Vec::with_capacity(refs.len());
                for r in refs {
                    items.push(self.object(r, depth + 1)?);
                }
                Value::Array(items)
            }
            0xD => {
                let (n, start) = self.length(at, info)?;
                let keys = self.refs(start, n)?;
                let values = self.refs(start + n * self.ref_size, n)?;
                let mut items = Vec::with_capacity(n);
                for (k, v) in keys.into_iter().zip(values) {
                    let key = match self.object(k, depth + 1)? {
                        Value::Str(s) => s,
                        other => format!("{other:?}"),
                    };
                    items.push((key, self.object(v, depth + 1)?));
                }
                Value::Dict(items)
            }
            _ => return Err(format!("an object of kind {kind:x}")),
        })
    }

    /// A count in the marker's low half, or in the number after it.
    fn length(&self, at: usize, info: u8) -> Result<(usize, usize), String> {
        if info != 0x0f {
            return Ok((usize::from(info), at + 1));
        }
        let m = *self.b.get(at + 1).ok_or("cut short")?;
        if m >> 4 != 0x1 {
            return Err("a length that is not a number".into());
        }
        let n = 1usize << (m & 0x0f).min(3);
        let s = self.b.get(at + 2..at + 2 + n).ok_or("cut short")?;
        let len = be(s) as usize;
        if len > self.b.len() {
            return Err("a length past the file".into());
        }
        Ok((len, at + 2 + n))
    }

    fn refs(&self, start: usize, n: usize) -> Result<Vec<usize>, String> {
        let s = self
            .b
            .get(start..start + n * self.ref_size)
            .ok_or("cut short")?;
        Ok(s.chunks(self.ref_size).map(|c| be(c) as usize).collect())
    }
}

/// The XML form: one value inside `<plist>`, its containers by their tags.
fn xml(text: &str) -> Result<Value, String> {
    let mut r = Reader::from_str(text);
    r.config_mut().trim_text(false);
    // The containers open, each with the key its next value goes under.
    let mut stack: Vec<(Value, Option<String>)> = Vec::new();
    let mut key: Option<String> = None;
    let mut top: Option<Value> = None;
    let mut buf = String::new();
    let mut leaf: Option<String> = None;
    let mut count = 0usize;
    loop {
        let e = r.read_event().map_err(|e| e.to_string())?;
        match e {
            Event::Start(t) => {
                let name = t.name().as_ref().to_owned();
                match name.as_str() {
                    "dict" | "array" => {
                        if stack.len() > MOST_DEPTH {
                            return Err("nested past what is read".into());
                        }
                        let c = if name == "dict" {
                            Value::Dict(Vec::new())
                        } else {
                            Value::Array(Vec::new())
                        };
                        stack.push((c, key.take()));
                    }
                    "plist" => {}
                    _ => {
                        leaf = Some(name);
                        buf.clear();
                    }
                }
            }
            Event::Empty(t) => {
                let name = t.name().as_ref().to_owned();
                let v = match name.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "dict" => Value::Dict(Vec::new()),
                    "array" => Value::Array(Vec::new()),
                    "string" => Value::Str(String::new()),
                    "data" => Value::Data(Vec::new()),
                    _ => continue,
                };
                count += 1;
                place(&mut stack, &mut key, &mut top, v)?;
            }
            Event::Text(t) => {
                if leaf.is_some() {
                    buf.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(g) => {
                if leaf.is_some() {
                    let name = g.xml_content(XmlVersion::Implicit1_0);
                    buf.push_str(&crate::html::decode(&format!("&{name};")));
                }
            }
            Event::CData(t) => {
                if leaf.is_some() {
                    buf.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::End(t) => {
                let name = t.name().as_ref().to_owned();
                match name.as_str() {
                    "dict" | "array" => {
                        let (c, k) = stack.pop().ok_or("a container closed twice")?;
                        key = k;
                        count += 1;
                        place(&mut stack, &mut key, &mut top, c)?;
                    }
                    "plist" => {}
                    "key" => {
                        key = Some(std::mem::take(&mut buf));
                        leaf = None;
                    }
                    _ => {
                        let Some(kind) = leaf.take() else { continue };
                        let t = std::mem::take(&mut buf);
                        let v = match kind.as_str() {
                            "string" => Value::Str(t),
                            "integer" => Value::Int(t.trim().parse().map_err(|_| "not a number")?),
                            "real" => Value::Real(t.trim().parse().map_err(|_| "not a number")?),
                            "date" => Value::Date(
                                crate::facts::iso_seconds(&t).ok_or("not a date")? as f64
                                    - 978_307_200.0,
                            ),
                            "data" => {
                                let clean: String =
                                    t.chars().filter(|c| !c.is_whitespace()).collect();
                                Value::Data(scour_flow::decode(&clean).unwrap_or_default())
                            }
                            _ => Value::Str(t),
                        };
                        count += 1;
                        place(&mut stack, &mut key, &mut top, v)?;
                    }
                }
                if count > MOST_VALUES {
                    return Err("more values than are read".into());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    top.ok_or_else(|| "no value in it".into())
}

/// A value read: into the container open, under its key, or the top one.
fn place(
    stack: &mut [(Value, Option<String>)],
    key: &mut Option<String>,
    top: &mut Option<Value>,
    v: Value,
) -> Result<(), String> {
    match stack.last_mut() {
        Some((Value::Dict(d), _)) => d.push((key.take().unwrap_or_default(), v)),
        Some((Value::Array(a), _)) => a.push(v),
        Some(_) => return Err("a value inside a value".into()),
        None if top.is_none() => *top = Some(v),
        None => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(flow: &Flow) -> Vec<String> {
        let Some(Block::Sheet(s)) = flow.blocks.first() else {
            panic!("a sheet")
        };
        s.rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| c.text.trim_start_matches('\u{2003}'))
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    }

    #[test]
    fn an_xml_list_is_its_keys_nested() {
        let x = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Örnek &amp; Co</string>
  <key>Version</key><integer>42</integer>
  <key>Ratio</key><real>0.5</real>
  <key>On</key><true/>
  <key>When</key><date>2024-05-01T08:12:33Z</date>
  <key>Blob</key><data>AAEC</data>
  <key>List</key><array><string>a</string><dict><key>inner</key><false/></dict></array>
</dict></plist>"#;
        let flow = flow(x.as_bytes()).unwrap();
        let t = texts(&flow);
        assert_eq!(t[0], "Key|Kind|Value");
        assert_eq!(t[1], "CFBundleName|String|Örnek & Co");
        assert_eq!(t[2], "Version|Number|42");
        assert_eq!(t[3], "Ratio|Number|0.5");
        assert_eq!(t[4], "On|Boolean|Yes");
        assert_eq!(t[5], "When|Date|2024-05-01 08:12:33 UTC");
        assert_eq!(t[6], "Blob|Data|3 bytes: 00 01 02");
        assert_eq!(t[7], "List|Array|2 items");
        assert_eq!(t[8], "1|String|a");
        assert_eq!(t[9], "2|Dictionary|1 key");
        assert_eq!(t[10], "inner|Boolean|No");
        let Some(Block::Sheet(s)) = flow.blocks.first() else {
            panic!()
        };
        assert_eq!(s.name, "Property list · 7 keys");
        assert!(s.rows[10].cells[0].text.starts_with("\u{2003}\u{2003}"));
    }

    /// `plistlib.dumps({'Name': 'Ada', 'N': 7, 'L': [True, 1.5], 'U': 'ğ'}, fmt=FMT_BINARY)`.
    #[test]
    fn a_binary_list_is_read_by_its_offsets() {
        let b: &[u8] = &[
            0x62, 0x70, 0x6c, 0x69, 0x73, 0x74, 0x30, 0x30, 0xd4, 0x01, 0x02, 0x03, 0x04, 0x05,
            0x06, 0x07, 0x0a, 0x54, 0x4e, 0x61, 0x6d, 0x65, 0x51, 0x4e, 0x51, 0x4c, 0x51, 0x55,
            0x53, 0x41, 0x64, 0x61, 0x10, 0x07, 0xa2, 0x08, 0x09, 0x09, 0x23, 0x3f, 0xf8, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x61, 0x01, 0x1f, 0x08, 0x11, 0x16, 0x18, 0x1a, 0x1c,
            0x20, 0x22, 0x25, 0x26, 0x2f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x32,
        ];
        let flow = flow(b).unwrap();
        let t = texts(&flow);
        assert_eq!(
            &t[1..],
            [
                "Name|String|Ada",
                "N|Number|7",
                "L|Array|2 items",
                "1|Boolean|Yes",
                "2|Number|1.5",
                "U|String|ğ"
            ]
        );
    }

    #[test]
    fn what_is_not_a_list_is_refused() {
        assert!(flow(b"bplist00 short").is_err());
        assert!(flow(b"hello").is_err());
    }
}
