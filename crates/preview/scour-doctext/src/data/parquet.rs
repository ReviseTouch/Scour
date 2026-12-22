//! A Parquet table: its end says its columns and how many rows, in Thrift's
//! compact form. The rows, packed column by column, are not read.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, listed, said};
use crate::program::count;

const MOST_COLUMNS: usize = 20_000;

struct Thrift<'a>(&'a [u8]);

enum Value<'a> {
    Number(i64),
    Bytes(&'a [u8]),
    Fields(Vec<(i64, Value<'a>)>),
    /// Told apart by nobody here, and passed over.
    Other,
}

impl<'a> Thrift<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&c, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(c)
    }

    fn long(&mut self) -> Option<u64> {
        let mut out = 0;
        for shift in (0..64).step_by(7) {
            let c = self.byte()?;
            out |= u64::from(c & 0x7f) << shift;
            if c & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }

    fn signed(&mut self) -> Option<i64> {
        let n = self.long()?;
        Some((n >> 1) as i64 ^ -((n & 1) as i64))
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (out, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(out)
    }

    /// The next field's number, after `last`, and its kind.
    fn field(&mut self, last: i64) -> Option<Option<(i64, u8)>> {
        let c = self.byte()?;
        if c == 0 {
            return Some(None);
        }
        let n = match c >> 4 {
            0 => self.signed()?,
            step => last.checked_add(i64::from(step))?,
        };
        Some(Some((n, c & 15)))
    }

    /// A list's length and the kind of what is in it.
    fn list(&mut self) -> Option<(u64, u8)> {
        let c = self.byte()?;
        let len = match c >> 4 {
            15 => self.long()?,
            n => u64::from(n),
        };
        Some((len, c & 15))
    }

    fn value(&mut self, kind: u8, deep: usize) -> Option<Value<'a>> {
        if deep > 32 {
            return None;
        }
        Some(match kind {
            1 | 2 => Value::Other,
            3 => Value::Number(i64::from(self.byte()? as i8)),
            4..=6 => Value::Number(self.signed()?),
            7 => {
                self.take(8)?;
                Value::Other
            }
            8 => {
                let len = usize::try_from(self.long()?).ok()?;
                Value::Bytes(self.take(len)?)
            }
            9 | 10 => {
                let (len, kind) = self.list()?;
                for _ in 0..len {
                    // A yes or no takes a byte only in a list.
                    if matches!(kind, 1 | 2) {
                        self.byte()?;
                    } else {
                        self.value(kind, deep + 1)?;
                    }
                }
                Value::Other
            }
            12 => {
                let mut out = Vec::new();
                let mut last = 0;
                while let Some((n, kind)) = self.field(last)? {
                    last = n;
                    out.push((n, self.value(kind, deep + 1)?));
                }
                Value::Fields(out)
            }
            _ => return None,
        })
    }
}

/// One step of the way to a column, or a column.
#[derive(Default)]
struct Column {
    name: String,
    kind: String,
    children: usize,
}

fn column(fields: &[(i64, Value)]) -> Column {
    let mut out = Column::default();
    let (mut kept, mut meant) = ("", "");
    for (n, v) in fields {
        match (n, v) {
            (1, Value::Number(n)) => {
                const KEPT: [&str; 8] = [
                    "bool", "int32", "int64", "int96", "float", "double", "bytes", "bytes",
                ];
                kept = KEPT.get(*n as usize).copied().unwrap_or("?");
            }
            (4, Value::Bytes(b)) => out.name = String::from_utf8_lossy(b).into_owned(),
            (5, Value::Number(n)) => out.children = usize::try_from(*n).unwrap_or(0),
            // What the number or the bytes stand for, as older files say it.
            (6, Value::Number(n)) => {
                const MEANT: [&str; 22] = [
                    "text",
                    "map",
                    "",
                    "list",
                    "enum",
                    "decimal",
                    "date",
                    "time",
                    "time",
                    "timestamp",
                    "timestamp",
                    "uint8",
                    "uint16",
                    "uint32",
                    "uint64",
                    "int8",
                    "int16",
                    "int32",
                    "int64",
                    "JSON",
                    "BSON",
                    "interval",
                ];
                meant = MEANT.get(*n as usize).copied().unwrap_or("");
            }
            (10, Value::Fields(one)) if meant.is_empty() => {
                meant = match one.first() {
                    Some((1, _)) => "text",
                    Some((2, _)) => "map",
                    Some((3, _)) => "list",
                    Some((4, _)) => "enum",
                    Some((5, _)) => "decimal",
                    Some((6, _)) => "date",
                    Some((7, _)) => "time",
                    Some((8, _)) => "timestamp",
                    Some((12, _)) => "JSON",
                    Some((13, _)) => "BSON",
                    Some((14, _)) => "UUID",
                    Some((15, _)) => "float16",
                    _ => "",
                };
            }
            _ => {}
        }
    }
    out.kind = if meant.is_empty() { kept } else { meant }.to_owned();
    out
}

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let end = b.len().checked_sub(8)?;
    if b.get(end + 4, 4)? != b"PAR1" {
        return None;
    }
    let len = u64::from(b.u32(end, Little)?);
    let mut t = Thrift(b.get(end.checked_sub(len)?, len as usize)?);
    let (mut steps, mut rows, mut by) = (Vec::new(), 0, String::new());
    let mut last = 0;
    while let Some((n, kind)) = t.field(last)? {
        last = n;
        match (n, kind) {
            (2, 9) => {
                let (len, kind) = t.list()?;
                for _ in 0..len.min(MOST_COLUMNS as u64) {
                    if let Value::Fields(fields) = t.value(kind, 0)? {
                        steps.push(column(&fields));
                    }
                }
                if len > MOST_COLUMNS as u64 {
                    break;
                }
            }
            (3, _) => {
                if let Value::Number(n) = t.value(kind, 0)? {
                    rows = usize::try_from(n).unwrap_or(0);
                }
            }
            (6, _) => {
                if let Value::Bytes(b) = t.value(kind, 0)? {
                    by = String::from_utf8_lossy(b).into_owned();
                }
            }
            _ => {
                t.value(kind, 0)?;
            }
        }
    }
    let columns = columns(&steps);
    let mut out = Builder::default();
    out.say_caption(&said("Parquet table"));
    let mut f = Facts::default();
    count(&mut f, "Rows", rows);
    count(&mut f, "Columns", columns.len());
    f.put("Made with", by);
    f.draw(&mut out);
    out.part("Columns");
    let aligns = vec![Align::Left, Align::Left];
    listed(&mut out, &["Name", "Kind"], aligns, &columns);
    Some(out.finish())
}

/// The columns by their way from the top, `person.name`: each step says how
/// many of the next are in it, and the first is the table.
fn columns(steps: &[Column]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    // The steps gone into, and how many of each are still to come.
    let mut way: Vec<(&str, usize)> = Vec::new();
    for step in steps.iter().skip(1) {
        while way.last().is_some_and(|w| w.1 == 0) {
            way.pop();
        }
        if let Some(w) = way.last_mut() {
            w.1 -= 1;
        }
        if step.children > 0 && way.len() < 64 {
            way.push((&step.name, step.children));
            continue;
        }
        let names: Vec<&str> = way
            .iter()
            .map(|w| w.0)
            .chain([step.name.as_str()])
            .collect();
        out.push(vec![names.join("."), step.kind.clone()]);
    }
    out
}
