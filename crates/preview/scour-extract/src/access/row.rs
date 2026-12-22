//! One row of an Access table: its fixed columns by their places, the others
//! by the offsets at the row's end, and what each value reads as.

use super::pages::{Pages, u16_at, u32_at};
use super::{Column, Table};
use crate::sqlite::Value;

/// A long text's bytes read, and the pieces it is gathered from.
const MOST_LONG: usize = 4096;
const MOST_PIECES: usize = 8;

/// Two bytes a letter.
pub(super) fn wide(b: &[u8]) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|x| u16::from_le_bytes(*x));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Text as Access 2000 and after keep it: two bytes a letter, or after a
/// mark one byte a letter, a zero turning from the one to the other.
fn text(b: &[u8]) -> String {
    let Some(rest) = b.strip_prefix(&[0xff, 0xfe]) else {
        return wide(b);
    };
    let mut out = String::new();
    for (n, part) in rest.split(|&c| c == 0).enumerate() {
        if n % 2 == 0 {
            out.extend(part.iter().map(|&c| char::from(c)));
        } else {
            out.push_str(&wide(part));
        }
    }
    out
}

/// The part of a row each column of its own length takes, by its turn.
fn offsets(b: &[u8], mask: usize, new: bool) -> Option<Vec<usize>> {
    let last = b.len().checked_sub(mask)?;
    if new {
        let count = usize::from(u16_at(b, last.checked_sub(2)?)?);
        return (0..=count)
            .map(|n| Some(usize::from(u16_at(b, last.checked_sub(4 + n * 2)?)?)))
            .collect();
    }
    // One byte an offset: where they pass 256 is listed after them.
    let count = usize::from(*b.get(last.checked_sub(1)?)?);
    let mut jumps = (b.len() - 1) / 256;
    let first = last.checked_sub(2 + jumps)?;
    if first.checked_sub(count)? / 256 < jumps {
        jumps -= 1;
    }
    let mut used = 0;
    (0..=count)
        .map(|n| {
            while used < jumps && usize::from(*b.get(last.checked_sub(2 + used)?)?) == n {
                used += 1;
            }
            Some(usize::from(*b.get(first.checked_sub(n)?)?) + used * 256)
        })
        .collect()
}

impl Table {
    /// A row's values, in the order of its columns.
    pub(super) fn values(&self, b: &[u8], db: &mut Pages) -> Option<Vec<Value>> {
        let head = if db.new { 2 } else { 1 };
        let count = if db.new {
            usize::from(u16_at(b, 0)?)
        } else {
            usize::from(*b.first()?)
        };
        let mask = count.div_ceil(8);
        let there = b.get(b.len().checked_sub(mask)?..)?;
        let places = if self.varies {
            offsets(b, mask, db.new)?
        } else {
            Vec::new()
        };
        let mut out = Vec::with_capacity(self.columns.len());
        for c in &self.columns {
            let set = there
                .get(c.number / 8)
                .is_some_and(|m| m >> (c.number % 8) & 1 == 1);
            // A yes or no is the bit itself.
            if c.kind == 1 {
                out.push(Value::Text(if set { "✓" } else { "" }.into()));
                continue;
            }
            let bytes = match c.fixed {
                Some(at) => b.get(head + at..head + at + c.len),
                None => match (places.get(c.turn), places.get(c.turn + 1)) {
                    (Some(&from), Some(&to)) => b.get(from..to),
                    _ => None,
                },
            };
            out.push(match bytes {
                Some(bytes) if set => value(c, bytes, db).unwrap_or(Value::Null),
                _ => Value::Null,
            });
        }
        Some(out)
    }
}

fn value(c: &Column, b: &[u8], db: &mut Pages) -> Option<Value> {
    Some(match c.kind {
        2 => Value::Int(i64::from(*b.first()?)),
        3 => Value::Int(i64::from(u16_at(b, 0)? as i16)),
        4 | 18 => Value::Int(i64::from(u32_at(b, 0)? as i32)),
        5 => {
            let n = i64::from_le_bytes(b.get(..8)?.try_into().ok()?);
            Value::Real(n as f64 / 10_000.0)
        }
        // By its own digits, not those of the wider number.
        6 => Value::Real(f32::from_bits(u32_at(b, 0)?).to_string().parse().ok()?),
        7 => Value::Real(f64::from_le_bytes(b.get(..8)?.try_into().ok()?)),
        8 => Value::Text(date(f64::from_le_bytes(b.get(..8)?.try_into().ok()?))?),
        10 if db.new => Value::Text(text(b)),
        10 => Value::Text(crate::cp1254_decode(b)),
        11 => Value::Blob(u32_at(b, 0)? as usize & 0x00ff_ffff),
        12 => {
            let long = long(b, db)?;
            Value::Text(if db.new {
                text(&long)
            } else {
                crate::cp1254_decode(&long)
            })
        }
        15 => Value::Text(guid(b)?),
        16 => Value::Text(decimal(b, c.scale)?),
        19 => Value::Int(i64::from_le_bytes(b.get(..8)?.try_into().ok()?)),
        _ => Value::Blob(b.len()),
    })
}

/// A long text's start: in the row, in a row of its own, or in a chain of
/// them.
fn long(b: &[u8], db: &mut Pages) -> Option<Vec<u8>> {
    let len = u32_at(b, 0)?;
    let most = (len as usize & 0x00ff_ffff).min(MOST_LONG);
    if len & 0x8000_0000 != 0 {
        let rest = b.get(12..)?;
        return Some(rest[..most.min(rest.len())].to_vec());
    }
    let mut next = u32_at(b, 4)?;
    let mut out = Vec::new();
    if len & 0x4000_0000 != 0 {
        out = db.pointed(next)?;
    } else {
        for _ in 0..MOST_PIECES {
            let piece = db.pointed(next)?;
            next = u32_at(&piece, 0)?;
            out.extend(&piece[4..]);
            if next == 0 || out.len() >= most {
                break;
            }
        }
    }
    out.truncate(most);
    Some(out)
}

/// Days and their parts since 30 December 1899: a date, and its time where
/// it has one.
fn date(days: f64) -> Option<String> {
    if !(-657_434.0..2_958_466.0).contains(&days) {
        return None;
    }
    // Before that day the part of a day still counts forward.
    let whole = days.trunc();
    let seconds = ((days - whole).abs() * 86_400.0).round() as i64;
    let text = crate::listing::written(whole as i64 * 86_400 - 2_209_161_600 + seconds);
    let (day, time) = text.split_at_checked(10)?;
    Some(match (whole as i64, seconds) {
        // A time alone is kept on the first day.
        (0, s) if s > 0 => format!("{:02}:{:02}", s / 3600, s / 60 % 60),
        (_, 0) => day.to_owned(),
        _ => format!("{day}{time}"),
    })
}

fn guid(b: &[u8]) -> Option<String> {
    let rest: String = b.get(8..16)?.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!(
        "{:08x}-{:04x}-{:04x}-{}-{}",
        u32_at(b, 0)?,
        u16_at(b, 4)?,
        u16_at(b, 6)?,
        &rest[..4],
        &rest[4..]
    ))
}

/// A number of up to 28 digits: its sign, then four words, the largest first.
fn decimal(b: &[u8], scale: u8) -> Option<String> {
    let mut n = 0u128;
    for word in 0..4 {
        n = n << 32 | u128::from(u32_at(b, 1 + word * 4)?);
    }
    let scale = usize::from(scale.min(28));
    let digits = format!("{n:0width$}", width = scale + 1);
    let (whole, part) = digits.split_at(digits.len() - scale);
    let sign = if b[0] & 0x80 != 0 { "-" } else { "" };
    let dot = if scale > 0 { "." } else { "" };
    Some(format!("{sign}{whole}{dot}{part}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_counted_from_the_thirtieth_of_december() {
        assert_eq!(date(1.0).unwrap(), "1899-12-31");
        assert_eq!(date(45_000.0).unwrap(), "2023-03-15");
        assert!(date(45_000.5).unwrap().starts_with("2023-03-15 12:00"));
        assert_eq!(date(0.75).unwrap(), "18:00");
        assert_eq!(date(f64::NAN), None);
    }

    #[test]
    fn text_turns_between_one_byte_and_two() {
        assert_eq!(text(b"\xff\xfeAda"), "Ada");
        assert_eq!(text(b"\xff\xfeI\0\x5f\x01\0k"), "Işk");
        assert_eq!(text(b"A\0\x5f\x01"), "Aş");
    }

    #[test]
    fn a_decimal_keeps_every_digit() {
        let mut b = [0u8; 17];
        b[13..].copy_from_slice(&12_345u32.to_le_bytes());
        assert_eq!(decimal(&b, 2).unwrap(), "123.45");
        b[0] = 0x80;
        assert_eq!(decimal(&b, 0).unwrap(), "-12345");
        assert_eq!(decimal(&b, 7).unwrap(), "-0.0012345");
    }
}
