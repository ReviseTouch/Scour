//! A NumPy array (`.npy`), and a bundle of them (`.npz`), as sheets: an
//! array's type and shape, and its first rows and columns as a grid — a
//! table's fields as its columns, an array of more than two dimensions by
//! its first slice. Only the bytes shown are read, whatever the array
//! weighs; a compressed bundle's arrays are inflated only as far.

use std::fs::File;
use std::io::Read;

use scour_flow::{Block, Flow, GridCell, GridRow, Sheet};

use crate::listing::{cell, grouped, read_at, sheet};
use crate::zip::{self, Entry};

/// Rows and columns a grid shows, past its heading and its index.
const ROWS: usize = scour_flow::MOST_SHEET_ROWS - 1;
const COLUMNS: usize = scour_flow::MOST_SHEET_COLUMNS - 1;
/// Bytes of a compressed array inflated at most.
const MOST_INFLATED: usize = 32 << 20;

/// Where an array's bytes are: a file from a point on, or inflated.
enum Source<'a> {
    File(&'a File, u64, u64),
    Memory(Vec<u8>),
}

impl Source<'_> {
    fn read(&self, at: u64, n: usize) -> Option<Vec<u8>> {
        match self {
            Source::File(f, base, len) => {
                if at.checked_add(n as u64)? > *len {
                    return None;
                }
                let mut out = vec![0u8; n];
                read_at(f, base + at, &mut out).then_some(out)
            }
            Source::Memory(m) => m.get(at as usize..at as usize + n).map(<[u8]>::to_vec),
        }
    }

    fn len(&self) -> u64 {
        match self {
            Source::File(_, _, len) => *len,
            Source::Memory(m) => m.len() as u64,
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Clone, Debug, PartialEq)]
struct Kind {
    /// `b i u f c U S M m O V`.
    code: char,
    size: usize,
    big: bool,
    /// A date's unit: `D`, `s`, `ms`, `us`, `ns`.
    unit: String,
}

#[derive(Debug)]
struct Header {
    fields: Vec<(String, Kind)>,
    fortran: bool,
    shape: Vec<u64>,
    data: u64,
}

impl Header {
    fn item(&self) -> usize {
        self.fields.iter().map(|(_, k)| k.size).sum()
    }
    fn count(&self) -> u64 {
        self.shape.iter().product()
    }
    fn kind_name(&self) -> String {
        if self.fields.len() == 1 && self.fields[0].0.is_empty() {
            kind_name(&self.fields[0].1)
        } else {
            format!("table of {} fields", self.fields.len())
        }
    }
    fn shape_name(&self) -> String {
        if self.shape.is_empty() {
            "one value".into()
        } else {
            self.shape
                .iter()
                .map(|&n| grouped(n))
                .collect::<Vec<_>>()
                .join(" × ")
        }
    }
}

fn kind_name(k: &Kind) -> String {
    match k.code {
        'b' => "bool".into(),
        'i' => format!("int{}", k.size * 8),
        'u' => format!("uint{}", k.size * 8),
        'f' => format!("float{}", k.size * 8),
        'c' => format!("complex{}", k.size * 8),
        'U' => format!("text of {} characters", k.size / 4),
        'S' => format!("bytes of {}", k.size),
        'M' => format!("datetime64[{}]", k.unit),
        'm' => format!("timedelta64[{}]", k.unit),
        'O' => "Python objects".into(),
        _ => format!("{} bytes", k.size),
    }
}

/// A type as NumPy writes it: `<f8`, `|b1`, `<U12`, `<M8[ns]`.
fn kind(descr: &str) -> Option<Kind> {
    let d = descr.trim();
    let (big, rest) = match d.chars().next()? {
        '>' => (true, &d[1..]),
        '<' | '|' | '=' => (false, &d[1..]),
        _ => (false, d),
    };
    let code = rest.chars().next()?;
    let digits: String = rest[1..].chars().take_while(char::is_ascii_digit).collect();
    let n: usize = digits.parse().unwrap_or(0);
    let unit = rest
        .split_once('[')
        .map(|(_, u)| u.trim_end_matches(']').to_owned())
        .unwrap_or_default();
    let size = match code {
        'U' => n * 4,
        'a' | 'S' | 'V' => n,
        // A pointer to a pickled object: written `|O`, without a size.
        'O' if n == 0 => 8,
        _ => n,
    };
    if size == 0 && code != 'S' {
        return None;
    }
    Some(Kind {
        code: if code == 'a' { 'S' } else { code },
        size,
        big,
        unit,
    })
}

/// The header's dictionary, Python's own literal.
fn header(head: &[u8]) -> Result<Header, String> {
    if !head.starts_with(b"\x93NUMPY") || head.len() < 10 {
        return Err("not a NumPy array".into());
    }
    let (len, start) = if head[6] == 1 {
        (usize::from(u16::from_le_bytes([head[8], head[9]])), 10)
    } else {
        (
            u32::from_le_bytes(
                head.get(8..12)
                    .ok_or("cut short")?
                    .try_into()
                    .map_err(|_| "cut short")?,
            ) as usize,
            12,
        )
    };
    let text = std::str::from_utf8(
        head.get(start..start + len)
            .ok_or("its header is cut short")?,
    )
    .map_err(|_| "its header is not text")?;
    let field = |key: &str| -> Option<&str> {
        let at = text.find(&format!("'{key}'"))? + key.len() + 2;
        Some(text[at..].trim_start().strip_prefix(':')?.trim_start())
    };
    let descr = field("descr").ok_or("no type")?;
    let fields = if let Some(list) = descr.strip_prefix('[') {
        // A table: `[('x', '<f4'), ('y', '<i4')]`.
        let mut out = Vec::new();
        for part in list.split("),").take(256) {
            let quoted: Vec<&str> = part.split('\'').skip(1).step_by(2).collect();
            if part.contains("]") && quoted.is_empty() {
                break;
            }
            let (Some(name), Some(t)) = (quoted.first(), quoted.get(1)) else {
                continue;
            };
            // A field with a shape of its own is shown as its bytes.
            let k = kind(t).ok_or("a field of an unknown type")?;
            out.push(((*name).to_owned(), k));
            if part.trim_end().ends_with(']') {
                break;
            }
        }
        out
    } else {
        let q = descr.chars().next().ok_or("no type")?;
        let end = descr[1..].find(q).ok_or("no type")?;
        vec![(
            String::new(),
            kind(&descr[1..1 + end]).ok_or("an unknown type")?,
        )]
    };
    if fields.is_empty() {
        return Err("no fields".into());
    }
    let fortran = field("fortran_order").is_some_and(|v| v.starts_with("True"));
    let shape_text = field("shape").ok_or("no shape")?;
    let close = shape_text.find(')').ok_or("no shape")?;
    let shape = shape_text[1..close]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.trim_end_matches('L')
                .parse::<u64>()
                .map_err(|_| "a shape that is not numbers")
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Header {
        fields,
        fortran,
        shape,
        data: (start + len) as u64,
    })
}

/// The array in `file`, as a book of one sheet.
pub(crate) fn npy(file: &File, len: u64) -> Result<Flow, String> {
    let mut head = vec![0u8; len.min(64 << 10) as usize];
    if !read_at(file, 0, &mut head) {
        return Err("cut short".into());
    }
    let h = header(&head)?;
    let src = Source::File(file, h.data, len.saturating_sub(h.data));
    Ok(Flow {
        blocks: vec![Block::Sheet(grid(&h, &src, String::new())?)],
        cut: false,
    }
    .bounded())
}

/// A bundle of arrays: what each is, then each one's grid.
pub(crate) fn npz(file: &mut File, len: u64) -> Result<Flow, String> {
    let mut names = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut read = 0u64;
    if !zip::load_central(file, len, &mut names, &mut read, |e| entries.push(e)) {
        return Err("no directory to list".into());
    }
    let mut summary = Vec::new();
    let mut sheets = Vec::new();
    for e in entries.iter().take(scour_flow::MOST_SHEET_ROWS - 1) {
        let name = String::from_utf8_lossy(e.name_in(&names)).into_owned();
        let shown = name.strip_suffix(".npy").unwrap_or(&name).to_owned();
        let Some(src) = source(file, len, e) else {
            summary.push(GridRow {
                cells: vec![cell(shown, false), cell("not read", false)],
            });
            continue;
        };
        let head = src.read(0, src.len().min(64 << 10) as usize);
        let h = head.as_deref().map(header);
        match h {
            Some(Ok(h)) => {
                summary.push(GridRow {
                    cells: vec![
                        cell(shown.clone(), false),
                        cell(h.kind_name(), false),
                        cell(h.shape_name(), false),
                        cell(crate::size(h.count() * h.item() as u64), true),
                    ],
                });
                if sheets.len() < scour_flow::MOST_SHEETS - 1 {
                    let src = match src {
                        Source::File(f, base, l) => {
                            Source::File(f, base + h.data, l.saturating_sub(h.data))
                        }
                        Source::Memory(m) => {
                            Source::Memory(m.get(h.data as usize..).unwrap_or_default().to_vec())
                        }
                    };
                    if let Ok(s) = grid(&h, &src, shown) {
                        sheets.push(s);
                    }
                }
            }
            _ => summary.push(GridRow {
                cells: vec![cell(shown, false), cell("not an array", false)],
            }),
        }
    }
    if summary.is_empty() {
        return Err("no arrays in it".into());
    }
    let mut blocks = vec![Block::Sheet(sheet(
        format!("{} arrays", summary.len()),
        &["Array", "Type", "Shape", "Size"],
        vec![crate::width_of(&summary, 0, 10, 40), 16.0, 14.0, 8.0],
        summary,
        entries.len() > scour_flow::MOST_SHEET_ROWS - 1,
    ))];
    blocks.extend(sheets.into_iter().map(Block::Sheet));
    Ok(Flow { blocks, cut: false }.bounded())
}

/// An entry's bytes: where they lie when stored, inflated as far as a grid
/// needs when compressed.
fn source<'a>(file: &'a mut File, len: u64, e: &Entry) -> Option<Source<'a>> {
    if e.encrypted() {
        return None;
    }
    let mut lhdr = [0u8; 30];
    if !zip::read_at(file, e.local_offset, &mut lhdr) {
        return None;
    }
    let nlen = u64::from(u16::from_le_bytes([lhdr[26], lhdr[27]]));
    let elen = u64::from(u16::from_le_bytes([lhdr[28], lhdr[29]]));
    let data = e.local_offset + 30 + nlen + elen;
    match e.method {
        0 => Some(Source::File(
            file,
            data,
            e.uncomp_size.min(len.saturating_sub(data)),
        )),
        8 => {
            use std::io::{Seek, SeekFrom};
            file.seek(SeekFrom::Start(data)).ok()?;
            let raw = (&*file).take(e.comp_size);
            let mut out = Vec::new();
            flate2::read::DeflateDecoder::new(raw)
                .take(MOST_INFLATED as u64)
                .read_to_end(&mut out)
                .ok()?;
            Some(Source::Memory(out))
        }
        _ => None,
    }
}

/// An array's first rows and columns: a table by its fields, a matrix by
/// its two last dimensions (first two, laid out as Fortran does), a list as
/// one column.
fn grid(h: &Header, src: &Source, name: String) -> Result<Sheet, String> {
    let item = h.item();
    if h.fields.iter().any(|(_, k)| k.code == 'O') {
        return Ok(sheet(
            title(&name, h),
            &["Array"],
            vec![40.0],
            vec![GridRow {
                cells: vec![cell("Python objects, pickled: not read here", false)],
            }],
            false,
        ));
    }
    let n = h.shape.len();
    let (rows, cols) = match n {
        0 => (1, 1),
        1 => (h.shape[0], 1),
        _ if h.fortran => (h.shape[0], h.shape[1]),
        _ => (h.shape[n - 2], h.shape[n - 1]),
    };
    let table = h.fields.len() > 1 || !h.fields[0].0.is_empty();
    let (rows_shown, cols_shown) = (
        rows.min(ROWS as u64) as usize,
        if table {
            1
        } else {
            cols.min(COLUMNS as u64) as usize
        },
    );
    let at = |r: usize, c: usize| -> u64 {
        let (r, c) = (r as u64, c as u64);
        if h.fortran {
            r + rows * c
        } else {
            r * cols + c
        }
    };
    // Rows read whole where they are contiguous; else value by value.
    let mut out = Vec::with_capacity(rows_shown);
    let contiguous = !h.fortran || cols_shown == 1;
    for r in 0..rows_shown {
        let mut cells = vec![GridCell {
            text: r.to_string(),
            color: Some([0x6d, 0x6b, 0x61]),
            ..GridCell::default()
        }];
        let values: Option<Vec<u8>> = if contiguous && !h.fortran {
            src.read(at(r, 0) * item as u64, cols_shown * item)
        } else {
            (0..cols_shown)
                .map(|c| src.read(at(r, c) * item as u64, item))
                .collect::<Option<Vec<_>>>()
                .map(|v| v.concat())
        };
        let Some(values) = values else { break };
        for one in values.chunks_exact(item) {
            let mut off = 0;
            for (_, k) in &h.fields {
                cells.push(value(&one[off..off + k.size], k));
                off += k.size;
            }
        }
        out.push(GridRow { cells });
    }
    let heads: Vec<String> = if table {
        h.fields.iter().map(|(n, _)| n.clone()).collect()
    } else if n == 0 {
        vec!["value".into()]
    } else {
        (0..cols_shown).map(|c| c.to_string()).collect()
    };
    let mut all_heads = vec![String::new()];
    all_heads.extend(heads);
    let refs: Vec<&str> = all_heads.iter().map(String::as_str).collect();
    let widths: Vec<f32> = std::iter::once(crate::width_of(&out, 0, 3, 10))
        .chain((1..refs.len()).map(|c| crate::width_of(&out, c, 6, 28)))
        .collect();
    let cut = rows > rows_shown as u64 || (!table && cols > cols_shown as u64);
    Ok(sheet(title(&name, h), &refs, widths, out, cut))
}

/// `weights · float32 · 300 × 768`, and which slice of more.
fn title(name: &str, h: &Header) -> String {
    let n = h.shape.len();
    let slices = if n > 2 {
        let rest: u64 = if h.fortran {
            h.shape[2..].iter().product()
        } else {
            h.shape[..n - 2].iter().product()
        };
        format!(" · the first of {} slices", grouped(rest))
    } else {
        String::new()
    };
    let mut parts = Vec::new();
    if !name.is_empty() {
        parts.push(name.to_owned());
    }
    parts.push(h.kind_name());
    parts.push(h.shape_name());
    format!("{}{slices}", parts.join(" · "))
}

fn value(b: &[u8], k: &Kind) -> GridCell {
    let int = |b: &[u8], signed: bool| -> i128 {
        let mut v: u128 = 0;
        if k.big {
            for &x in b {
                v = (v << 8) | u128::from(x);
            }
        } else {
            for &x in b.iter().rev() {
                v = (v << 8) | u128::from(x);
            }
        }
        let bits = b.len() * 8;
        if signed && bits < 128 && v >> (bits - 1) & 1 == 1 {
            (v as i128) - (1i128 << bits)
        } else {
            v as i128
        }
    };
    let float = |b: &[u8]| -> String {
        let mut a = b.to_vec();
        if k.big {
            a.reverse();
        }
        match a.len() {
            2 => number(f64::from(half(u16::from_le_bytes([a[0], a[1]])))),
            4 => {
                let f = f32::from_le_bytes([a[0], a[1], a[2], a[3]]);
                number32(f)
            }
            8 => number(f64::from_le_bytes(a.try_into().unwrap_or([0; 8]))),
            _ => hex(b),
        }
    };
    let (text, right) = match k.code {
        'b' => (
            (if b.iter().any(|&x| x != 0) {
                "True"
            } else {
                "False"
            })
            .to_owned(),
            false,
        ),
        'i' => (int(b, true).to_string(), true),
        'u' => (int(b, false).to_string(), true),
        'f' => (float(b), true),
        'c' => {
            let half_len = b.len() / 2;
            let (re, im) = (float(&b[..half_len]), float(&b[half_len..]));
            let sign = if im.starts_with('-') { "" } else { "+" };
            (format!("{re}{sign}{im}j"), true)
        }
        'U' => {
            let s: String = b
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| {
                    if k.big {
                        u32::from_be_bytes(*c)
                    } else {
                        u32::from_le_bytes(*c)
                    }
                })
                .take_while(|&u| u != 0)
                .filter_map(char::from_u32)
                .collect();
            (s, false)
        }
        'S' => {
            let end = b.iter().rposition(|&x| x != 0).map_or(0, |e| e + 1);
            (
                b[..end].iter().map(|&c| crate::cp1252_char(c)).collect(),
                false,
            )
        }
        'M' | 'm' => {
            let v = int(b, true) as i64;
            if v == i64::MIN {
                ("NaT".into(), false)
            } else if k.code == 'm' {
                (format!("{v} {}", k.unit), true)
            } else {
                (date(v, &k.unit), false)
            }
        }
        _ => (hex(b), false),
    };
    cell(text, right)
}

/// A datetime64 in its unit, as UTC.
fn date(v: i64, unit: &str) -> String {
    let (secs, day) = match unit {
        "D" => (v.saturating_mul(86_400), true),
        "h" => (v.saturating_mul(3600), false),
        "m" => (v.saturating_mul(60), false),
        "s" => (v, false),
        "ms" => (v.div_euclid(1000), false),
        "us" => (v.div_euclid(1_000_000), false),
        "ns" => (v.div_euclid(1_000_000_000), false),
        _ => return format!("{v} {unit}"),
    };
    let t = crate::utc(secs);
    if t.is_empty() {
        return format!("{v} {unit}");
    }
    if day { t[..10].to_owned() } else { t }
}

/// A float as short as it reads back, in exponent form when far from one.
fn number(x: f64) -> String {
    if x == 0.0 || !x.is_finite() || (1e-4..1e16).contains(&x.abs()) {
        format!("{x}")
    } else {
        format!("{x:e}")
    }
}

fn number32(x: f32) -> String {
    if x == 0.0 || !x.is_finite() || (1e-4..1e16).contains(&x.abs()) {
        format!("{x}")
    } else {
        format!("{x:e}")
    }
}

/// IEEE half precision to single.
fn half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1f;
    let frac = f32::from(h & 0x3ff);
    sign * match exp {
        0 => frac * 2f32.powi(-24),
        31 if frac == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + frac / 1024.0) * 2f32.powi(i32::from(e) - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npy_bytes(descr: &str, shape: &str, fortran: bool, data: &[u8]) -> Vec<u8> {
        let mut h = format!(
            "{{'descr': {descr}, 'fortran_order': {}, 'shape': {shape}, }}",
            if fortran { "True" } else { "False" }
        );
        while (10 + h.len() + 1) % 64 != 0 {
            h.push(' ');
        }
        h.push('\n');
        let mut b = b"\x93NUMPY\x01\x00".to_vec();
        b.extend((h.len() as u16).to_le_bytes());
        b.extend(h.as_bytes());
        b.extend(data);
        b
    }

    fn cells(flow: &Flow, sheet: usize) -> Vec<Vec<String>> {
        let Block::Sheet(s) = &flow.blocks[sheet] else {
            panic!("a sheet")
        };
        s.rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
            .collect()
    }

    fn file_of(bytes: &[u8]) -> (File, u64) {
        let dir = std::env::temp_dir().join(format!("scour-npy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(format!("{}.bin", bytes.len()));
        std::fs::write(&p, bytes).unwrap();
        let f = File::open(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        (f, bytes.len() as u64)
    }

    #[test]
    fn a_matrix_is_its_rows_and_columns() {
        let data: Vec<u8> = [1.5f64, -2.0, 0.1, 1e-9, 3.0, 4.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let b = npy_bytes("'<f8'", "(2, 3)", false, &data);
        let (f, len) = file_of(&b);
        let flow = npy(&f, len).unwrap();
        let c = cells(&flow, 0);
        assert_eq!(c[0], ["", "0", "1", "2"]);
        assert_eq!(c[1], ["0", "1.5", "-2", "0.1"]);
        assert_eq!(c[2], ["1", "1e-9", "3", "4"]);
        let Block::Sheet(s) = &flow.blocks[0] else {
            panic!()
        };
        assert_eq!(s.name, "float64 · 2 × 3");
        // The same values laid out as Fortran does: by columns.
        let data: Vec<u8> = [1.5f64, 1e-9, -2.0, 3.0, 0.1, 4.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let (f, len) = file_of(&npy_bytes("'<f8'", "(2, 3)", true, &data));
        assert_eq!(cells(&npy(&f, len).unwrap(), 0)[2], ["1", "1e-9", "3", "4"]);
    }

    #[test]
    fn a_table_is_its_fields() {
        let mut data = Vec::new();
        for (x, name) in [(7i32, "ada"), (-1, "bob")] {
            data.extend(x.to_le_bytes());
            let mut s = [0u8; 8];
            for (i, ch) in name.chars().enumerate() {
                s[i * 4..i * 4 + 4].copy_from_slice(&(ch as u32).to_le_bytes());
                if i == 1 {
                    break;
                }
            }
            data.extend(s);
        }
        let b = npy_bytes("[('n', '<i4'), ('name', '<U2')]", "(2,)", false, &data);
        let (f, len) = file_of(&b);
        let c = cells(&npy(&f, len).unwrap(), 0);
        assert_eq!(c[0], ["", "n", "name"]);
        assert_eq!(c[1], ["0", "7", "ad"]);
        assert_eq!(c[2], ["1", "-1", "bo"]);
    }

    #[test]
    fn types_read_as_numpy_writes_them() {
        assert_eq!(value(&[0x00, 0x3c], &kind("<f2").unwrap()).text, "1");
        assert_eq!(value(&[0xff], &kind("|i1").unwrap()).text, "-1");
        assert_eq!(value(&[0xff], &kind("|u1").unwrap()).text, "255");
        assert_eq!(value(&[0, 0, 1, 0], &kind(">i4").unwrap()).text, "256");
        assert_eq!(
            value(&19_844i64.to_le_bytes(), &kind("<M8[D]").unwrap()).text,
            "2024-05-01"
        );
        assert_eq!(value(&[1], &kind("|b1").unwrap()).text, "True");
        assert_eq!(kind("|O").map(|k| (k.code, k.size)), Some(('O', 8)));
        assert!(header(b"not numpy").is_err());
    }
}
