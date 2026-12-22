//! A Kindle book (`.mobi`, `.azw`, `.azw3`, `.prc`) as a flow: its cover,
//! title, author and the rest of what its header says, then its text — the
//! records unpacked as PalmDOC packs them and drawn as the HTML they are,
//! with the pictures it points at. A book locked to a reader says so; one
//! packed with Huffman tables shows its cover and its facts.

use scour_flow::Flow;

use crate::build::Builder;
use crate::facts::Facts;

/// Bytes of text unpacked at most.
const MOST_TEXT: usize = 16 << 20;

struct Book<'a> {
    b: &'a [u8],
    records: Vec<usize>,
}

impl<'a> Book<'a> {
    fn record(&self, i: usize) -> Option<&'a [u8]> {
        let start = *self.records.get(i)?;
        let end = self.records.get(i + 1).copied().unwrap_or(self.b.len());
        self.b.get(start..end.max(start))
    }
}

pub fn flow(bytes: &[u8]) -> Result<Flow, String> {
    if bytes.len() < 78 || &bytes[60..68] != b"BOOKMOBI" && &bytes[60..68] != b"TEXtREAd" {
        return Err("not a Kindle book".into());
    }
    let count = usize::from(be16(bytes, 76).ok_or("cut short")?);
    let records: Vec<usize> = (0..count)
        .filter_map(|i| be32(bytes, 78 + i * 8).map(|o| o as usize))
        .collect();
    let book = Book { b: bytes, records };
    let r0 = book.record(0).ok_or("no first record")?;
    let compression = be16(r0, 0).unwrap_or(1);
    let text_records = usize::from(be16(r0, 8).unwrap_or(0));
    let encryption = be16(r0, 12).unwrap_or(0);
    let palm_name = String::from_utf8_lossy(&bytes[..32])
        .trim_end_matches('\0')
        .replace('_', " ");

    let mut title = palm_name;
    let mut facts = Facts::default();
    let mut cover: Option<&[u8]> = None;
    let mut utf8 = false;
    let mut extra_flags = 0u16;
    let mut first_image = usize::MAX;
    let mut version = 0;
    let mut said: Vec<(u32, String)> = Vec::new();
    if r0.get(16..20) == Some(b"MOBI") {
        let header_len = be32(r0, 20).unwrap_or(0) as usize;
        utf8 = be32(r0, 28) == Some(65001);
        version = be32(r0, 36).unwrap_or(0);
        let (name_at, name_len) = (
            be32(r0, 84).unwrap_or(0) as usize,
            be32(r0, 88).unwrap_or(0) as usize,
        );
        if let Some(n) = r0.get(name_at..name_at + name_len) {
            title = decode(n, utf8);
        }
        first_image = be32(r0, 108).map_or(usize::MAX, |v| v as usize);
        if header_len >= 0xe4 {
            extra_flags = be16(r0, 0xf2).unwrap_or(0);
        }
        if be32(r0, 128).is_some_and(|f| f & 0x40 != 0) {
            said = exth(r0.get(16 + header_len..).unwrap_or_default(), utf8);
        }
        let get = |t: u32| {
            said.iter()
                .filter(|(k, _)| *k == t)
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>()
        };
        if let Some(t) = get(503).into_iter().next() {
            title = t;
        }
        facts.put("Author", get(100).join(", "));
        facts.put("Publisher", get(101).join(", "));
        facts.put(
            "Published",
            get(106)
                .into_iter()
                .next()
                .map(|d| d.chars().take(10).collect::<String>())
                .unwrap_or_default(),
        );
        facts.put("ISBN", get(104).join(", "));
        facts.put("Language", get(524).join(", "));
        facts.put("Subject", get(105).join(", "));
        facts.put("Contributor", get(108).join(", "));
        facts.put("Rights", get(109).join(", "));
        // The cover: an offset from the first picture's record.
        let cover_at = said
            .iter()
            .find(|(k, _)| *k == 201)
            .and_then(|(_, v)| v.parse::<usize>().ok());
        if let Some(off) = cover_at
            && first_image != usize::MAX
        {
            cover = book.record(first_image + off);
        }
    }
    let description = said.iter().find(|(k, _)| *k == 103).map(|(_, v)| v.clone());

    let mut b = Builder::default();
    if let Some(c) = cover {
        b.picture(c, Some((14.0, 21.0)));
    }
    b.heading(1);
    b.words(title.trim(), false);
    b.end_heading();
    let kind = if &bytes[60..68] == b"TEXtREAd" {
        "PalmDOC"
    } else if version >= 8 {
        "Kindle (KF8)"
    } else {
        "Mobipocket"
    };
    b.caption(&format!("E-book · {kind}"));
    facts.draw(&mut b);
    if let Some(d) = description {
        crate::html::read(&d, &mut b, &mut |_| None);
    }

    if encryption != 0 {
        b.caption("Its text is locked to a reader: only what its header says is shown.");
        return Ok(b.finish());
    }
    if compression == 17480 {
        b.caption("Its text is packed with Huffman tables, which are not read here.");
        return Ok(b.finish());
    }
    let mut text: Vec<u8> = Vec::new();
    for i in 1..=text_records {
        let Some(rec) = book.record(i) else { break };
        let rec = trimmed(rec, extra_flags);
        match compression {
            2 => palmdoc(rec, &mut text),
            _ => text.extend_from_slice(rec),
        }
        if text.len() > MOST_TEXT {
            break;
        }
    }
    // A KF8 book's text is its first flow; its style sheets follow it.
    if version >= 8
        && be32(r0, 0xc4).is_some_and(|n| n > 1)
        && let Some(fdst) = be32(r0, 0xc0).and_then(|i| book.record(i as usize))
        && fdst.starts_with(b"FDST")
        && let Some(end) = be32(fdst, 16)
    {
        text.truncate(end as usize);
    }
    let html = decode(&text, utf8);
    // A picture is named by its record, `recindex="00012"`, counted from one.
    let html = html
        .replace("recindex=\"", "src=\"rec:")
        .replace("recindex='", "src='rec:");
    b.rule();
    crate::html::read(&html, &mut b, &mut |src| {
        // KF8 names it `kindle:embed:000A?mime=image/jpeg`, counted in base 32.
        let n = match src.strip_prefix("kindle:embed:") {
            Some(code) => usize::from_str_radix(code.split('?').next()?, 32).ok()?,
            None => src
                .strip_prefix("rec:")?
                .trim_start_matches('0')
                .parse()
                .ok()?,
        };
        (first_image != usize::MAX)
            .then(|| book.record(first_image + n - 1).map(<[u8]>::to_vec))
            .flatten()
    });
    Ok(b.finish())
}

/// The header's own records: type, length, value.
fn exth(b: &[u8], utf8: bool) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if b.get(0..4) != Some(b"EXTH") {
        return out;
    }
    let count = be32(b, 8).unwrap_or(0);
    let mut at = 12;
    for _ in 0..count.min(4096) {
        let (Some(kind), Some(len)) = (be32(b, at), be32(b, at + 4)) else {
            break;
        };
        let len = len as usize;
        if len < 8 {
            break;
        }
        let data = b.get(at + 8..at + len).unwrap_or_default();
        let value = match kind {
            201..=203 | 116 | 125 | 131 => data
                .iter()
                .fold(0u64, |v, &x| (v << 8) | u64::from(x))
                .to_string(),
            _ => decode(data, utf8),
        };
        out.push((kind, value));
        at += len;
    }
    out
}

/// A text record without the bytes its trailing entries add.
fn trimmed(rec: &[u8], flags: u16) -> &[u8] {
    let mut end = rec.len();
    let mut f = flags >> 1;
    while f != 0 {
        if f & 1 != 0 {
            // A size written backwards, its first byte's high bit set.
            let mut size = 0usize;
            let mut shift = 0;
            let mut i = end;
            while i > 0 && shift < 28 {
                i -= 1;
                let v = rec[i];
                size |= usize::from(v & 0x7f) << shift;
                shift += 7;
                if v & 0x80 != 0 {
                    break;
                }
            }
            end = end.saturating_sub(size);
        }
        f >>= 1;
    }
    if flags & 1 != 0 && end > 0 {
        end = end.saturating_sub(usize::from(rec[end - 1] & 3) + 1);
    }
    &rec[..end]
}

/// PalmDOC's LZ77: literals, runs of literals, a space and a letter in
/// one byte, and pairs reaching back up to 2047 bytes.
fn palmdoc(src: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        i += 1;
        match c {
            0x01..=0x08 => {
                let n = usize::from(c).min(src.len() - i);
                out.extend_from_slice(&src[i..i + n]);
                i += n;
            }
            0x00 | 0x09..=0x7f => out.push(c),
            0xc0..=0xff => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
            0x80..=0xbf => {
                let Some(&c2) = src.get(i) else { break };
                i += 1;
                let pair = (u16::from(c) << 8) | u16::from(c2);
                let back = usize::from((pair >> 3) & 0x7ff);
                let n = usize::from(pair & 7) + 3;
                if back == 0 || back > out.len() - start {
                    continue;
                }
                for _ in 0..n {
                    let b = out[out.len() - back];
                    out.push(b);
                }
            }
        }
    }
}

fn decode(b: &[u8], utf8: bool) -> String {
    if utf8 {
        String::from_utf8_lossy(b).into_owned()
    } else {
        b.iter().map(|&c| scour_extract::cp1252_char(c)).collect()
    }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palmdoc_unpacks_its_four_kinds_of_byte() {
        let mut out = Vec::new();
        // "ab", a space and "c", two literals, then back 3 for 3.
        palmdoc(&[b'a', b'b', 0xe3, 0x02, b'x', b'y', 0x80, 0x18], &mut out);
        assert_eq!(out, b"ab cxycxy");
    }

    #[test]
    fn trailing_entries_are_trimmed() {
        // A multibyte count of one extra byte, then an entry of three
        // bytes whose size, 0x83, is its last.
        let rec = [b'h', b'i', 0x01, 9, 9, 0x83];
        assert_eq!(trimmed(&rec, 0b11), b"h");
        assert_eq!(trimmed(&[b'h', b'i', 9, 9, 0x83], 0b10), b"hi");
    }

    /// A book of one text record, uncompressed, with an EXTH author.
    fn book() -> Vec<u8> {
        let text = b"<html><body><h1>Bir</h1><p>Merhaba d\xfcnya</p></body></html>".to_vec();
        let mut r0 = vec![0u8; 16];
        r0[0..2].copy_from_slice(&1u16.to_be_bytes());
        r0[4..8].copy_from_slice(&(text.len() as u32).to_be_bytes());
        r0[8..10].copy_from_slice(&1u16.to_be_bytes());
        let mut mobi = vec![0u8; 0xe8];
        mobi[0..4].copy_from_slice(b"MOBI");
        mobi[4..8].copy_from_slice(&0xe8u32.to_be_bytes());
        mobi[12..16].copy_from_slice(&1252u32.to_be_bytes());
        mobi[20..24].copy_from_slice(&6u32.to_be_bytes());
        mobi[112..116].copy_from_slice(&0x40u32.to_be_bytes());
        mobi[92..96].copy_from_slice(&u32::MAX.to_be_bytes());
        r0.extend(&mobi);
        // In the book's own code page, as its text is.
        let author = b"Ada \xd6rnek";
        let mut exth = b"EXTH".to_vec();
        exth.extend(((12 + 8 + author.len()) as u32).to_be_bytes());
        exth.extend(1u32.to_be_bytes());
        exth.extend(100u32.to_be_bytes());
        exth.extend(((8 + author.len()) as u32).to_be_bytes());
        exth.extend(author);
        r0.extend(&exth);
        let name_at = r0.len();
        r0.extend(b"Deneme Kitap");
        r0[16 + 68..16 + 72].copy_from_slice(&(name_at as u32).to_be_bytes());
        r0[16 + 72..16 + 76].copy_from_slice(&12u32.to_be_bytes());
        let mut b = vec![0u8; 78 + 2 * 8 + 2];
        b[..6].copy_from_slice(b"Deneme");
        b[60..68].copy_from_slice(b"BOOKMOBI");
        b[76..78].copy_from_slice(&2u16.to_be_bytes());
        let r0_at = b.len();
        let r1_at = r0_at + r0.len();
        b[78..82].copy_from_slice(&(r0_at as u32).to_be_bytes());
        b[86..90].copy_from_slice(&(r1_at as u32).to_be_bytes());
        b.extend(r0);
        b.extend(text);
        b
    }

    #[test]
    fn a_book_is_its_title_its_author_and_its_text() {
        let flow = flow(&book()).unwrap();
        let t = flow.text();
        assert!(t.contains("Deneme Kitap"), "{t}");
        assert!(t.contains("Ada Örnek"), "{t}");
        assert!(t.contains("Merhaba dünya"), "{t}");
    }

    #[test]
    fn what_is_no_book_is_refused() {
        assert!(flow(&[0u8; 100]).is_err());
    }
}
