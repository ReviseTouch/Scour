//! A dBase table — dBase's, FoxPro's, Clipper's, a shapefile's attributes:
//! a header, its fields' names, kinds and widths, then records of fixed
//! width. Shown as a sheet, as a SQLite table is, and searched a row a line.

use std::io::Read;

use scour_flow::{Block, Flow};

use crate::sqlite::{Value, line, sheet};

/// Rows shown, as a SQLite table's.
const ROWS: usize = 500;
/// Records read at a time.
const BATCH: usize = 4096;

struct Field {
    name: String,
    kind: u8,
    width: usize,
}

struct Table {
    fields: Vec<Field>,
    records: u32,
    header: usize,
    record: usize,
    /// The code page the header names: Windows-1254 by its id, 0xCA.
    turkish: bool,
}

/// Whether `head`, a file's first 32 bytes, opens a dBase table: a version
/// dBase writes, a date, and lengths that agree.
pub fn is_dbase(head: &[u8]) -> bool {
    head.len() >= 32
        && matches!(
            head[0],
            0x02 | 0x03 | 0x30 | 0x31 | 0x32 | 0x43 | 0x63 | 0x83 | 0x8B | 0xCB | 0xF5 | 0xFB
        )
        && (1..=12).contains(&head[2])
        && (1..=31).contains(&head[3])
        && u16::from_le_bytes([head[8], head[9]]) >= 33
        && u16::from_le_bytes([head[10], head[11]]) >= 1
}

fn table(bytes: &[u8]) -> Result<Table, String> {
    if !is_dbase(bytes) {
        return Err("not a dBase table".into());
    }
    let header = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let mut fields = Vec::new();
    let mut at = 32;
    while at + 32 <= header.min(bytes.len()) && bytes[at] != 0x0D {
        let d = &bytes[at..at + 32];
        let end = d[..11].iter().position(|&b| b == 0).unwrap_or(11);
        fields.push(Field {
            name: String::from_utf8_lossy(&d[..end]).into_owned(),
            kind: d[11],
            width: usize::from(d[16])
                | if d[11] == b'C' {
                    usize::from(d[17]) << 8
                } else {
                    0
                },
        });
        at += 32;
    }
    Ok(Table {
        fields,
        records: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        header,
        record: usize::from(u16::from_le_bytes([bytes[10], bytes[11]])),
        turkish: bytes[29] == 0xCA,
    })
}

impl Table {
    /// One record's values; `None` for one marked deleted.
    fn values(&self, record: &[u8]) -> Option<Vec<Value>> {
        if record.first() == Some(&b'*') {
            return None;
        }
        let mut at = 1;
        let mut out = Vec::with_capacity(self.fields.len());
        for f in &self.fields {
            let raw = record.get(at..at + f.width).unwrap_or_default();
            at += f.width;
            out.push(self.value(f.kind, raw));
        }
        Some(out)
    }

    fn value(&self, kind: u8, raw: &[u8]) -> Value {
        let text = || {
            let t = match std::str::from_utf8(raw) {
                Ok(s) => s.to_owned(),
                Err(_) if self.turkish => crate::cp1254_decode(raw),
                Err(_) => raw.iter().map(|&b| crate::cp1252_char(b)).collect(),
            };
            t.trim_matches(|c: char| c == ' ' || c == '\0').to_owned()
        };
        match kind {
            b'C' | b'V' => match text() {
                t if t.is_empty() => Value::Null,
                t => Value::Text(t),
            },
            b'N' | b'F' => match text().parse::<f64>() {
                Ok(n) if n.fract() == 0.0 && n.abs() < 1e15 => Value::Int(n as i64),
                Ok(n) => Value::Real(n),
                Err(_) => Value::Null,
            },
            b'D' => match text() {
                t if t.len() == 8 => Value::Text(format!("{}-{}-{}", &t[..4], &t[4..6], &t[6..])),
                _ => Value::Null,
            },
            b'I' if raw.len() == 4 => Value::Int(i64::from(i32::from_le_bytes([
                raw[0], raw[1], raw[2], raw[3],
            ]))),
            b'B' | b'O' if raw.len() == 8 => {
                Value::Real(f64::from_le_bytes(raw.try_into().unwrap_or([0; 8])))
            }
            // Logical, memo blocks in a file beside it, pictures: not words.
            _ => Value::Null,
        }
    }

    fn names(&self) -> Vec<String> {
        self.fields.iter().map(|f| f.name.clone()).collect()
    }
}

/// The table in `bytes` as a sheet named `name`: its first rows.
pub fn dbase(bytes: &[u8], name: &str) -> Result<Flow, String> {
    let t = table(bytes)?;
    let rows = bytes
        .get(t.header..)
        .unwrap_or_default()
        .chunks(t.record.max(1))
        .take(t.records as usize)
        .filter_map(|r| t.values(r))
        .take(ROWS + 1)
        .collect();
    let block = Block::Sheet(sheet(name, &t.names(), rows));
    Ok(Flow {
        blocks: vec![block],
        cut: false,
    }
    .bounded())
}

/// Every record of the table read from `file`, a row a line —
/// `name · field: value` — at most `cap` bytes of words.
pub fn dbase_words(mut file: impl Read, name: &str, cap: usize) -> Result<String, String> {
    let mut head = vec![0u8; 32];
    file.read_exact(&mut head).map_err(|e| e.to_string())?;
    let header = usize::from(u16::from_le_bytes([head[8], head[9]])).max(32);
    head.resize(header, 0);
    file.read_exact(&mut head[32..])
        .map_err(|e| e.to_string())?;
    let t = table(&head)?;
    let names = t.names();
    let mut out = String::new();
    let mut batch = vec![0u8; t.record.max(1) * BATCH];
    let mut left = t.records as usize;
    while left > 0 && out.len() < cap {
        let want = left.min(BATCH) * t.record.max(1);
        let got = read_full(&mut file, &mut batch[..want]).map_err(|e| e.to_string())?;
        for record in batch[..got].chunks_exact(t.record.max(1)) {
            if let Some(values) = t.values(record) {
                line(&mut out, name, &names, None, &values);
            }
        }
        if got < want {
            break;
        }
        left -= want / t.record.max(1);
    }
    Ok(out)
}

/// As much of `buf` as the reader has.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dBase III table of two fields and three records, one deleted.
    fn made() -> Vec<u8> {
        let mut b = vec![0x03, 126, 11, 29];
        b.extend(3u32.to_le_bytes());
        b.extend((32u16 + 2 * 32 + 1).to_le_bytes());
        b.extend((1u16 + 10 + 5).to_le_bytes());
        b.resize(32, 0);
        b[29] = 0xCA;
        let field = |name: &[u8], kind: u8, width: u8| {
            let mut d = vec![0u8; 32];
            d[..name.len()].copy_from_slice(name);
            d[11] = kind;
            d[16] = width;
            d
        };
        b.extend(field(b"AD", b'C', 10));
        b.extend(field(b"YAS", b'N', 5));
        b.push(0x0D);
        b.extend(b" \xDEahin     ");
        b.extend(b"   42");
        b.extend(b"*Silinmi\xFE  ");
        b.extend(b"    1");
        b.extend(b" Ay\xFEe      ");
        b.extend(b"  7.5");
        b
    }

    #[test]
    fn a_table_is_its_rows_in_its_code_page() {
        let text = dbase_words(made().as_slice(), "kisi", 1 << 20).unwrap();
        assert_eq!(
            text,
            "kisi · AD: Şahin · YAS: 42\nkisi · AD: Ayşe · YAS: 7.5\n"
        );
        assert!(is_dbase(&made()[..32]));
        assert!(!is_dbase(
            b"PK\x03\x04 and the rest of a zip, long enough....."
        ));
    }

    #[test]
    fn a_table_is_drawn_as_a_sheet() {
        let flow = dbase(&made(), "kisi").unwrap();
        let Block::Sheet(sheet) = &flow.blocks[0] else {
            panic!("a sheet");
        };
        assert_eq!(sheet.rows.len(), 3, "the heading and two records left");
        assert_eq!(sheet.rows[1].cells[0].text, "Şahin");
    }
}
