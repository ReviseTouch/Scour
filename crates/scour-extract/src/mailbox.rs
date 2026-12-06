//! A mailbox (`.mbox`): its messages as a sheet — when, from whom, about
//! what, how large — read as it streams, one header block a message, the
//! bodies passed over. A Google Takeout export of many gigabytes lists its
//! first messages at once and counts the rest as far as a budget goes.

use std::fs::File;
use std::io::{BufRead, BufReader};

use scour_flow::{Block, Flow, GridRow};

use crate::listing::{cell, sheet};

fn grouped(n: usize) -> String {
    crate::listing::grouped(n as u64)
}

const ROWS: usize = scour_flow::MOST_SHEET_ROWS - 1;
/// Bytes read to count messages past those listed.
const MOST_COUNTED: u64 = 2 << 30;
/// A header block longer than this is not read further.
const MOST_HEADER: usize = 64 << 10;

#[derive(Default)]
struct Message {
    date: String,
    from: String,
    subject: String,
    size: u64,
}

pub(crate) fn mbox(file: File) -> Result<Flow, String> {
    let mut r = BufReader::with_capacity(256 << 10, file);
    let mut line = Vec::new();
    let mut rows: Vec<Message> = Vec::new();
    let mut count = 0usize;
    let mut read = 0u64;
    let mut prev_blank = true;
    let mut in_header = false;
    let mut header: Vec<u8> = Vec::new();
    let mut current: Option<Message> = None;
    let mut message_start = 0u64;
    let mut whole = true;
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let at = read;
        read += n as u64;
        if prev_blank && line.starts_with(b"From ") {
            if let Some(mut m) = current.take() {
                m.size = at - message_start;
                rows.push(m);
            }
            count += 1;
            message_start = at;
            if count <= ROWS {
                current = Some(Message::default());
                in_header = true;
                header.clear();
            } else if read > MOST_COUNTED {
                whole = false;
                break;
            }
            prev_blank = false;
            continue;
        }
        if count == 0 {
            return Err("not a mailbox".into());
        }
        let blank = line.iter().all(|c| c.is_ascii_whitespace());
        if in_header {
            if blank {
                in_header = false;
                if let Some(m) = current.as_mut() {
                    fill(m, &header);
                }
            } else if header.len() < MOST_HEADER {
                header.extend_from_slice(&line);
            }
        }
        prev_blank = blank;
    }
    if let Some(mut m) = current.take() {
        if in_header {
            fill(&mut m, &header);
        }
        m.size = read - message_start;
        rows.push(m);
    }
    if count == 0 {
        return Err("not a mailbox".into());
    }
    let grid: Vec<GridRow> = rows
        .into_iter()
        .map(|m| GridRow {
            cells: vec![
                cell(m.date, false),
                cell(m.from, false),
                cell(m.subject, false),
                cell(crate::size(m.size), true),
            ],
        })
        .collect();
    let shown = grid.len();
    let name = match (whole, count) {
        (true, 1) => "1 message".to_owned(),
        (true, n) if n == shown => format!("{} messages", grouped(n)),
        (true, n) => format!("the first {} of {} messages", grouped(shown), grouped(n)),
        (false, n) => format!(
            "the first {} of more than {} messages",
            grouped(shown),
            grouped(n)
        ),
    };
    let widths = vec![
        10.0,
        crate::width_of(&grid, 1, 12, 30),
        crate::width_of(&grid, 2, 20, 70),
        7.0,
    ];
    Ok(Flow {
        blocks: vec![Block::Sheet(sheet(
            name,
            &["Date", "From", "Subject", "Size"],
            widths,
            grid,
            shown < count,
        ))],
        cut: false,
    }
    .bounded())
}

/// A message's date, sender and subject, out of its header block.
fn fill(m: &mut Message, header: &[u8]) {
    let text = raw_text(header);
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            if let Some((_, v)) = fields.last_mut() {
                v.push(' ');
                v.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            fields.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    let get = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    m.subject = get("subject").map(words).unwrap_or_default();
    m.from = get("from").map(|f| sender(&words(f))).unwrap_or_default();
    m.date = get("date").map(date).unwrap_or_default();
}

/// Header bytes as text: UTF-8 when they are, else Windows-1252.
fn raw_text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec())
        .unwrap_or_else(|_| b.iter().map(|&c| crate::cp1252_char(c)).collect())
}

/// `"Ada Örnek" <ada@example.com>` as `Ada Örnek`; an address alone as it is.
fn sender(f: &str) -> String {
    match f.split_once('<') {
        Some((name, addr)) => {
            let name = name.trim().trim_matches('"').trim();
            if name.is_empty() {
                addr.trim_end_matches('>').trim().to_owned()
            } else {
                name.to_owned()
            }
        }
        None => f.trim().to_owned(),
    }
}

/// RFC 2047's encoded words decoded: `=?UTF-8?B?…?=`, `=?iso-8859-9?Q?…?=`.
fn words(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    let mut last_encoded = false;
    while let Some(at) = rest.find("=?") {
        let (before, after) = rest.split_at(at);
        let Some((charset, tail)) = after[2..].split_once('?') else {
            break;
        };
        let Some((enc, tail)) = tail.split_once('?') else {
            break;
        };
        let Some(end) = tail.find("?=") else { break };
        let data = &tail[..end];
        // White space between two encoded words is not text.
        if !(last_encoded && before.trim().is_empty()) {
            out.push_str(before);
        }
        let bytes = match enc.to_ascii_uppercase().as_str() {
            "B" => {
                let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
                let padded = format!("{clean}{}", "=".repeat((4 - clean.len() % 4) % 4));
                scour_flow::decode(&padded).unwrap_or_default()
            }
            _ => q(data),
        };
        out.push_str(&in_charset(&bytes, charset));
        last_encoded = true;
        rest = &tail[end + 2..];
    }
    out.push_str(rest);
    out
}

fn q(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'_' => out.push(b' '),
            b'=' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'='),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

fn in_charset(b: &[u8], charset: &str) -> String {
    let c = charset.split('*').next().unwrap_or("").to_ascii_lowercase();
    match c.as_str() {
        "iso-8859-9" | "windows-1254" | "cp1254" => crate::cp1254_decode(b),
        "iso-8859-1" | "windows-1252" | "us-ascii" | "latin1" | "cp1252" => {
            b.iter().map(|&x| crate::cp1252_char(x)).collect()
        }
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// `Wed, 01 May 2024 09:12:33 +0300` as `2024-05-01 06:12` in UTC.
fn date(d: &str) -> String {
    let d = d.split_once(',').map_or(d, |(_, r)| r).trim();
    let p: Vec<&str> = d.split_whitespace().collect();
    let parse = || -> Option<String> {
        let day: i64 = p.first()?.parse().ok()?;
        const MONTHS: [&str; 12] = [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ];
        let mon = p.get(1)?.to_ascii_lowercase();
        let month = MONTHS.iter().position(|m| mon.starts_with(m))? as i64 + 1;
        let mut year: i64 = p.get(2)?.parse().ok()?;
        if year < 100 {
            year += if year < 50 { 2000 } else { 1900 };
        }
        let t: Vec<i64> = p
            .get(3)?
            .split(':')
            .filter_map(|x| x.parse().ok())
            .collect();
        let zone = p.get(4).copied().unwrap_or("+0000");
        let off = if zone.len() == 5 && (zone.starts_with('+') || zone.starts_with('-')) {
            let v: i64 = zone[1..].parse().ok()?;
            let s = (v / 100) * 3600 + (v % 100) * 60;
            if zone.starts_with('-') { -s } else { s }
        } else {
            0
        };
        let days = days_from_civil(year, month, day);
        let secs = days * 86_400
            + t.first().copied().unwrap_or(0) * 3600
            + t.get(1).copied().unwrap_or(0) * 60
            + t.get(2).copied().unwrap_or(0)
            - off;
        Some(crate::utc(secs))
    };
    parse().unwrap_or_else(|| d.to_owned())
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailbox_is_its_messages() {
        let mbox = "From ada@example.com Wed May  1 09:12:33 2024\n\
From: =?UTF-8?B?QWRhIMOWcm5law==?= <ada@example.com>\n\
Subject: =?iso-8859-9?Q?G=FCnaydin?=\n =?UTF-8?Q?_d=C3=BCnya?=\n\
Date: Wed, 01 May 2024 09:12:33 +0300\n\
\n\
Body line\n\
>From a quoted line\n\
\n\
From bob@example.com Thu May  2 10:00:00 2024\n\
From: bob@example.com\n\
Subject: Second\n\
Date: 2 May 2024 10:00:00 -0000\n\
\n\
Two\n";
        let dir = std::env::temp_dir().join(format!("scour-mbox-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.mbox");
        std::fs::write(&p, mbox).unwrap();
        let flow = super::mbox(File::open(&p).unwrap()).unwrap();
        std::fs::remove_file(&p).unwrap();
        let Block::Sheet(s) = &flow.blocks[0] else {
            panic!()
        };
        assert_eq!(s.name, "2 messages");
        let t = |r: usize, c: usize| s.rows[r].cells[c].text.clone();
        assert_eq!(t(1, 0), "2024-05-01 06:12");
        assert_eq!(t(1, 1), "Ada Örnek");
        assert_eq!(t(1, 2), "Günaydin dünya");
        assert_eq!(t(2, 1), "bob@example.com");
        assert_eq!(t(2, 2), "Second");
        assert_eq!(t(2, 0), "2024-05-02 10:00");
    }

    #[test]
    fn what_is_no_mailbox_is_refused() {
        let dir = std::env::temp_dir().join(format!("scour-mbox-no-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("b.mbox");
        std::fs::write(&p, "hello\nworld\n").unwrap();
        assert!(super::mbox(File::open(&p).unwrap()).is_err());
        std::fs::remove_file(&p).unwrap();
    }
}
