//! What the readers of structured files share: a table of what a file says
//! of itself — a label and its value — and a table of what it lists, held
//! to a table's bounds with what is left out counted below it.

use scour_flow::{Align, Said};

use crate::build::Builder;

/// What a label says: the file's own words, or Scour's about it.
pub(crate) enum Value {
    Theirs(String),
    Ours(Said),
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Theirs(s)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Theirs(s.to_owned())
    }
}

impl From<Said> for Value {
    fn from(s: Said) -> Self {
        Value::Ours(s)
    }
}

/// Scour's own words, to be translated: every one is in the catalogue
/// (`tests/words.rs`).
pub(crate) fn said(msgid: &str) -> Said {
    Said::new(msgid)
}

/// A count, its thousands parted as its reader's language does.
pub(crate) fn number(n: usize) -> Said {
    Said::new("{}").with(scour_mesh::grouped(n))
}

/// Labels and values, in order; an empty value is not a row.
#[derive(Default)]
pub(crate) struct Facts(Vec<(String, Value)>);

impl Facts {
    pub fn put(&mut self, label: &str, value: impl Into<Value>) {
        let value = value.into();
        if !matches!(&value, Value::Theirs(v) if v.trim().is_empty()) {
            self.0.push((label.to_owned(), value));
        }
    }

    /// The first of them all.
    pub fn first(&mut self, label: &str, value: impl Into<Value>) {
        self.0.insert(0, (label.to_owned(), value.into()));
    }

    /// The facts as a table of two columns; a value's lines each a line.
    pub fn draw(&self, b: &mut Builder) {
        if self.0.is_empty() || !b.table(vec![Align::Left, Align::Left]) {
            return;
        }
        for (label, value) in &self.0 {
            b.row(false);
            b.cell();
            b.say(&said(label));
            b.cell();
            match value {
                Value::Theirs(text) => lines(b, text),
                Value::Ours(words) => b.say(words),
            }
        }
        b.end_table();
    }
}

/// Text whose lines are each a paragraph of their own.
pub(crate) fn lines(b: &mut Builder, text: &str) {
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            b.flush();
        }
        b.words(line, false);
    }
}

/// A table with a heading row: as many of `rows` as a table holds, and a
/// line under it saying how many more there were.
pub(crate) fn listed(b: &mut Builder, heads: &[&str], aligns: Vec<Align>, rows: &[Vec<String>]) {
    if rows.is_empty() || !b.table(aligns) {
        return;
    }
    b.row(true);
    for h in heads {
        b.cell();
        b.say(&said(h));
    }
    let room = scour_flow::MOST_ROWS - 1;
    for row in rows.iter().take(room) {
        b.row(false);
        for text in row {
            b.cell();
            lines(b, text);
        }
    }
    b.end_table();
    if rows.len() > room {
        b.say_caption(
            &said("And {} more, not listed.").with(scour_mesh::grouped(rows.len() - room)),
        );
    }
}

/// Seconds since 1970 as `2026-11-28 13:04:05 UTC`; empty when unset.
pub(crate) fn utc(secs: i64) -> String {
    let t = scour_extract::utc(secs);
    if t.is_empty() {
        return t;
    }
    format!("{t}:{:02} UTC", secs.rem_euclid(60))
}

/// Windows's time — hundreds of nanoseconds since 1601 — as [`utc`] writes it.
pub(crate) fn filetime(ticks: u64) -> String {
    if ticks == 0 {
        return String::new();
    }
    let secs = (ticks / 10_000_000) as i64 - 11_644_473_600;
    utc(secs)
}

/// Bytes as hexadecimal pairs, `ab:cd:ef`.
pub(crate) fn hex(bytes: &[u8], sep: &str) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(sep)
}

/// A count of seconds as `1 h 02 min`, `3 min 05 s`, `12 s`.
pub(crate) fn duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s {
        s if s >= 3600 => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
        s if s >= 60 => format!("{} min {:02} s", s / 60, s % 60),
        s => format!("{s} s"),
    }
}

/// An ISO 8601 date and time, `2024-05-01T08:12:33.5+03:00`, as seconds
/// since 1970; a date alone is its midnight, and no zone is UTC.
pub(crate) fn iso_seconds(text: &str) -> Option<i64> {
    let t = text.trim();
    let num = |s: &str| s.parse::<i64>().ok();
    let year = num(t.get(0..4)?)?;
    let (month, day, rest) = if t.get(4..5) == Some("-") {
        (
            num(t.get(5..7)?)?,
            num(t.get(8..10)?)?,
            t.get(10..).unwrap_or(""),
        )
    } else {
        (
            num(t.get(4..6)?)?,
            num(t.get(6..8)?)?,
            t.get(8..).unwrap_or(""),
        )
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut secs = days_from_civil(year, month, day) * 86_400;
    let rest = rest.strip_prefix(['T', ' ']).unwrap_or(rest);
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ':')
        .collect();
    let clock: Vec<i64> = if digits.contains(':') {
        digits.split(':').filter_map(num).collect()
    } else {
        digits
            .as_bytes()
            .chunks(2)
            .filter_map(|c| num(std::str::from_utf8(c).ok()?))
            .collect()
    };
    secs += clock.first().copied().unwrap_or(0) * 3600
        + clock.get(1).copied().unwrap_or(0) * 60
        + clock.get(2).copied().unwrap_or(0);
    let zone = &rest[digits.len()..];
    let zone = zone.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = zone.chars().next().filter(|c| matches!(c, '+' | '-')) {
        let z: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
        let (h, m) = (
            z.get(0..2).and_then(num).unwrap_or(0),
            z.get(2..4).and_then(num).unwrap_or(0),
        );
        let off = h * 3600 + m * 60;
        secs += if sign == '+' { -off } else { off };
    }
    Some(secs)
}

/// Days since 1970 of a date in the proleptic Gregorian calendar.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Now, in seconds since 1970.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A length in metres as a walker reads it: `850 m`, `12.4 km`.
pub(crate) fn metres(m: f64) -> String {
    if m >= 10_000.0 {
        format!("{:.0} km", m / 1000.0)
    } else if m >= 1000.0 {
        format!("{:.1} km", m / 1000.0)
    } else {
        format!("{m:.0} m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_times_are_read_with_their_zones() {
        assert_eq!(iso_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_seconds("2024-05-01T08:12:33Z"), Some(1_714_551_153));
        assert_eq!(
            iso_seconds("2024-05-01T11:12:33+03:00"),
            Some(1_714_551_153)
        );
        assert_eq!(iso_seconds("2024-05-01T08:12:33.250Z"), Some(1_714_551_153));
        assert_eq!(iso_seconds("20240501T081233Z"), Some(1_714_551_153));
        assert_eq!(iso_seconds("2024-05-01"), Some(1_714_521_600));
        assert_eq!(iso_seconds("not a date"), None);
        assert_eq!(utc(1_714_551_153), "2024-05-01 08:12:33 UTC");
        assert_eq!(filetime(133_590_247_530_000_000), "2024-05-01 08:12:33 UTC");
        assert_eq!(duration(3725.0), "1 h 02 min");
        assert_eq!(duration(185.0), "3 min 05 s");
    }
}
