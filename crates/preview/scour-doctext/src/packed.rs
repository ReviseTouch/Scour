//! A file packed on its own (`dump.sql.gz`, `driver.ko.zst`): what packed it,
//! how large it is unpacked, and what is in it — the first of it unpacked and
//! shown as a file of its own.

use std::io::Read as _;

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, said};

/// Unpacked at most, and how much of that is shown when it is text.
const MOST: u64 = 8 << 20;
const MOST_TEXT: usize = 96 << 10;

/// What packed `head`, by its first bytes.
fn packer(head: &[u8]) -> Option<&'static str> {
    Some(match head {
        [0x1f, 0x8b, 8, ..] => "gzip",
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => "xz",
        [0x28, 0xb5, 0x2f, 0xfd, ..] => "Zstandard",
        [b'B', b'Z', b'h', b'1'..=b'9', 0x31, 0x41, 0x59, 0x26, ..] => "bzip2",
        [b'L', b'Z', b'I', b'P', ..] => "lzip",
        _ => return None,
    })
}

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let packer = packer(b.head())?;
    let mut inside = Vec::new();
    // A file cut short, or shown from its ends, still gives its beginning.
    let read = scour_extract::unpacked(b.head()).and_then(|r| {
        r.take(MOST + 1)
            .read_to_end(&mut inside)
            .map_err(|e| e.to_string())
    });
    if inside.is_empty() && b.len() > 64 {
        return Some(Err("nothing could be unpacked".into()));
    }
    let whole = read.is_ok() && inside.len() as u64 <= MOST;
    let size = if whole {
        Some(inside.len() as u64)
    } else {
        unpacked_size(b, packer)
    };
    let mut out = Builder::default();
    out.say_caption(&said("Packed file"));
    let mut f = Facts::default();
    f.put("Packed with", packer);
    f.put(
        "Name inside",
        name_inside(b.head(), packer).unwrap_or_default(),
    );
    f.put(
        "Size unpacked",
        size.map(scour_extract::size).unwrap_or_default(),
    );
    f.draw(&mut out);
    if inside.is_empty() {
        return Some(Ok(out.finish()));
    }
    out.part("What is in it");
    let Some(text) = as_text(&inside) else {
        let mut flow = out.finish();
        let within = crate::known::unpacked(&Ends::whole(&inside));
        flow.cut |= within.cut;
        flow.blocks.extend(within.blocks);
        return Some(Ok(flow));
    };
    let shown = first_lines(&text, MOST_TEXT);
    out.code_block(shown);
    if shown.len() < text.len() || !whole {
        out.say_caption(&said("The first {} of it.").with(scour_extract::size(shown.len() as u64)));
    }
    Some(Ok(out.finish()))
}

/// The name gzip keeps of what it packed.
fn name_inside(head: &[u8], packer: &str) -> Option<String> {
    let flags = *head.get(3)?;
    if packer != "gzip" || flags & 8 == 0 {
        return None;
    }
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + usize::from(u16::from_le_bytes([*head.get(10)?, *head.get(11)?]));
    }
    let name = head.get(at..)?;
    let end = name.iter().take(1024).position(|&c| c == 0)?;
    Some(scour_extract::cp1252_decode(&name[..end]))
}

/// How large it is unpacked, where the file says so without being unpacked.
fn unpacked_size(b: &Ends, packer: &str) -> Option<u64> {
    match packer {
        // Its last four bytes, wrong past 4 GB: believed only when they agree
        // with what was unpacked, and no packing makes a thousandth.
        "gzip" => {
            let n = u64::from(b.u32(b.len().checked_sub(4)?, Little)?);
            (n > MOST && b.len() < 1 << 32).then_some(n)
        }
        "xz" => xz_size(b),
        "Zstandard" => zstd_size(b.head()),
        _ => None,
    }
}

/// The sum of the sizes in an xz file's index, found from its last bytes.
fn xz_size(b: &Ends) -> Option<u64> {
    let foot = b.len().checked_sub(12)?;
    if b.get(foot + 10, 2)? != b"YZ" {
        return None;
    }
    let size = (u64::from(b.u32(foot + 4, Little)?) + 1) * 4;
    let mut index = b.get(foot.checked_sub(size)?, usize::try_from(size).ok()?)?;
    let mut number = || -> Option<u64> {
        let mut out = 0;
        for shift in (0..63).step_by(7) {
            let (&byte, rest) = index.split_first()?;
            index = rest;
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    };
    // A zero that says this is the index, then how many blocks.
    if number()? != 0 {
        return None;
    }
    let blocks = number()?;
    let mut total = 0u64;
    for _ in 0..blocks {
        number()?;
        total = total.checked_add(number()?)?;
    }
    Some(total)
}

/// The size a Zstandard frame's head declares, when it does.
fn zstd_size(head: &[u8]) -> Option<u64> {
    let d = *head.get(4)?;
    let single = d & 0x20 != 0;
    let at = 5 + usize::from(!single) + [0, 1, 2, 4][usize::from(d & 3)];
    let n = |len: usize| -> Option<u64> {
        let mut b = [0u8; 8];
        b[..len].copy_from_slice(head.get(at..at + len)?);
        Some(u64::from_le_bytes(b))
    };
    match d >> 6 {
        0 if single => n(1),
        0 => None,
        1 => n(2).map(|x| x + 256),
        2 => n(4),
        _ => n(8),
    }
}

/// `bytes` as text, if that is what they are: UTF-8 or, with hardly a control
/// character, the Windows-1254 a Turkish file without a mark is taken for.
pub(crate) fn as_text(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(8192)];
    if head.is_empty() || head.contains(&0) {
        return None;
    }
    let bytes = &bytes[..bytes.len().min(MOST_TEXT * 2)];
    match std::str::from_utf8(bytes) {
        Ok(s) => return Some(s.to_owned()),
        // Cut inside a letter.
        Err(e) if e.error_len().is_none() => {
            return Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned());
        }
        Err(_) => {}
    }
    let odd = head
        .iter()
        .filter(|&&c| c < 0x20 && !matches!(c, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b))
        .count();
    (odd * 200 < head.len()).then(|| scour_extract::cp1254_decode(bytes))
}

/// The start of `text`, up to `most` bytes, ending where a line does.
fn first_lines(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let line = text[..end].rfind('\n').filter(|&n| n > end / 2);
    &text[..line.unwrap_or(end)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn shown(b: &[u8]) -> String {
        flow(&Ends::whole(b)).unwrap().unwrap().bounded().text()
    }

    fn gzip(name: Option<&str>, data: &[u8]) -> Vec<u8> {
        let mut g = flate2::GzBuilder::new();
        if let Some(n) = name {
            g = g.filename(n);
        }
        let mut w = g.write(Vec::new(), flate2::Compression::fast());
        w.write_all(data).unwrap();
        w.finish().unwrap()
    }

    #[test]
    fn a_packed_text_is_read() {
        let t = shown(&gzip(
            Some("dump.sql"),
            "CREATE TABLE ev (ad TEXT); -- şehir\n".as_bytes(),
        ));
        assert!(
            t.contains("gzip\nName inside\ndump.sql\nSize unpacked\n37 B"),
            "{t}"
        );
        assert!(t.contains("CREATE TABLE ev (ad TEXT); -- şehir"), "{t}");
    }

    #[test]
    fn a_long_one_is_begun_and_says_so() {
        let long = "a line of it\n".repeat(20_000);
        let t = shown(&gzip(None, long.as_bytes()));
        assert!(
            t.contains("The first 96.0 KiB of it.") || t.contains("The first 96 KB of it."),
            "{t:.400}"
        );
    }

    #[test]
    fn a_packed_program_is_shown_as_the_program() {
        let t = shown(&gzip(None, b"\0asm\x01\0\0\0"));
        assert!(t.contains("What is in it\nWebAssembly module"), "{t}");
    }

    #[test]
    fn a_damaged_one_gives_what_it_can() {
        let whole = gzip(None, "words that are read\n".repeat(3000).as_bytes());
        assert!(shown(&whole[..whole.len() - 20]).contains("words that are read"));
        assert!(
            flow(&Ends::whole(
                &[[0x1f, 0x8b, 8, 0].as_slice(), &[9; 200]].concat()
            ))
            .unwrap()
            .is_err()
        );
    }

    #[test]
    fn sizes_a_file_declares_are_read_without_unpacking() {
        // A single segment with its size in two bytes, then in four.
        assert_eq!(zstd_size(&[0x28, 0xb5, 0x2f, 0xfd, 0x60, 0, 1]), Some(512));
        assert_eq!(
            zstd_size(&[0x28, 0xb5, 0x2f, 0xfd, 0xa0, 0, 0, 1, 0]),
            Some(65536)
        );
        assert_eq!(zstd_size(&[0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x58]), None);
        // An xz index of one block, 1000 bytes unpacked, and its footer.
        let index = [0, 1, 20, 0xe8, 7, 0, 0, 0, 1, 2, 3, 4];
        let foot = [0, 0, 0, 0, 2, 0, 0, 0, 0, 1, b'Y', b'Z'];
        let b = [&b"\xfd7zXZ\0"[..], &index, &foot].concat();
        assert_eq!(xz_size(&Ends::whole(&b)), Some(1000));
    }
}
