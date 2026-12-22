//! A drawing's file as what it is: pairs of a number that says what follows,
//! and that. Two lines each in the usual form; the one in bytes is written
//! out as the usual one first.

use std::borrow::Cow;

use super::BINARY;

/// The pairs from a place on: copied to come back to it.
#[derive(Clone, Copy)]
pub(super) struct Pairs<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Pairs<'a> {
    pub fn new(text: &'a str) -> Pairs<'a> {
        Pairs { text, at: 0 }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    fn line(&mut self) -> Option<&'a str> {
        let rest = self.text.get(self.at..).filter(|r| !r.is_empty())?;
        let end = rest.find('\n').unwrap_or(rest.len());
        self.at += (end + 1).min(rest.len());
        Some(rest[..end].trim_end_matches('\r'))
    }
}

impl<'a> Iterator for Pairs<'a> {
    type Item = (i32, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let code = self.line()?.trim();
            let after = self.at;
            let value = self.line()?;
            match code.parse() {
                Ok(999) => {}
                Ok(code) => return Some((code, value)),
                // A line lost: the pairs go on from the next that reads.
                Err(_) => self.at = after,
            }
        }
    }
}

/// The file's text in its own code page.
pub(super) fn text(bytes: &[u8]) -> Cow<'_, str> {
    if let Some(rest) = bytes.strip_prefix(BINARY) {
        return Cow::Owned(written_out(rest));
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => page(bytes).decode_without_bom_handling(bytes).0,
    }
}

/// The page the head names, `ANSI_1254`; without one, Western Europe's.
fn page(bytes: &[u8]) -> &'static encoding_rs::Encoding {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(16 << 10)]);
    head.split("$DWGCODEPAGE")
        .nth(1)
        .and_then(|rest| rest.lines().nth(2))
        .and_then(|name| {
            let number = name.trim().to_ascii_lowercase().replace("ansi_", "");
            let label = match number.as_str() {
                "932" => "shift_jis".to_owned(),
                "936" => "gbk".to_owned(),
                "949" => "euc-kr".to_owned(),
                "950" => "big5".to_owned(),
                n => format!("windows-{n}"),
            };
            encoding_rs::Encoding::for_label(label.as_bytes())
        })
        .unwrap_or(encoding_rs::WINDOWS_1252)
}

/// The form in bytes, as the lines it stands for.
fn written_out(mut b: &[u8]) -> String {
    fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
        let (head, rest) = b.split_first_chunk::<N>()?;
        *b = rest;
        Some(*head)
    }
    // Before 2000 a number was one byte, 255 saying two follow.
    let wide = b.get(..2) == Some(&[0, 0]);
    let mut out = String::with_capacity(b.len() * 2);
    let mut one = || -> Option<()> {
        let code = if wide {
            u16::from_le_bytes(take(&mut b)?)
        } else {
            match take::<1>(&mut b)?[0] {
                255 => u16::from_le_bytes(take(&mut b)?),
                n => u16::from(n),
            }
        };
        let value = match code {
            10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => {
                f64::from_le_bytes(take(&mut b)?).to_string()
            }
            60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => {
                i16::from_le_bytes(take(&mut b)?).to_string()
            }
            90..=99 | 420..=429 | 440..=459 | 1071 => i32::from_le_bytes(take(&mut b)?).to_string(),
            160..=169 => i64::from_le_bytes(take(&mut b)?).to_string(),
            290..=299 => take::<1>(&mut b)?[0].to_string(),
            310..=319 | 1004 => {
                let len = usize::from(take::<1>(&mut b)?[0]);
                b = b.get(len..)?;
                String::new()
            }
            _ => {
                let end = b.iter().position(|&c| c == 0)?;
                let text = String::from_utf8_lossy(&b[..end]).replace(['\n', '\r'], " ");
                b = &b[end + 1..];
                text
            }
        };
        out.push_str(&code.to_string());
        out.push('\n');
        out.push_str(&value);
        out.push('\n');
        Some(())
    };
    while one().is_some() {}
    out
}
