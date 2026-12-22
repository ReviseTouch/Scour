//! The words in a file no reader here knows the shape of — a database of a
//! kind not read by its rows: its runs of text, as `strings` finds them, a
//! run a line. UTF-8, a byte that is not UTF-8 read as Windows-1254 (an old
//! Turkish record's letters), and UTF-16, as Access and Windows write it.

use std::io::Read;

/// Characters a run needs to be words and not chance.
const SHORTEST: usize = 4;
const CHUNK: usize = 1 << 20;

/// The runs of text in `file`, at most `cap` bytes of them.
pub fn strings(mut file: impl Read, cap: usize) -> std::io::Result<String> {
    let mut out = String::new();
    let mut buf = vec![0u8; CHUNK];
    // What a chunk ended in the middle of, carried into the next.
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let n = file.read(&mut buf)?;
        let mut hay = std::mem::take(&mut carry);
        hay.extend_from_slice(&buf[..n]);
        let end = n == 0;
        let keep = if end { 0 } else { tail_of_text(&hay) };
        let cut = hay.len() - keep;
        single(&hay[..cut], &mut out);
        wide(&hay[..cut], &mut out);
        carry.extend_from_slice(&hay[cut..]);
        if end || out.len() >= cap {
            break;
        }
    }
    out.truncate(floor(&out, cap));
    Ok(out)
}

/// How many bytes at the end may be a run going on into the next chunk.
fn tail_of_text(b: &[u8]) -> usize {
    b.iter()
        .rev()
        .take(4096)
        .take_while(|&&x| x >= 0x20 || x == b'\t' || x == 0)
        .count()
}

fn floor(s: &str, at: usize) -> usize {
    (0..=at.min(s.len()))
        .rev()
        .find(|&i| s.is_char_boundary(i))
        .unwrap_or(0)
}

/// Runs of single-byte and UTF-8 text.
fn single(b: &[u8], out: &mut String) {
    let mut run = String::new();
    let mut i = 0;
    while i < b.len() {
        let x = b[i];
        let width = match x {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => 1,
        };
        let utf8 = (width > 1)
            .then(|| {
                b.get(i..i + width)
                    .and_then(|s| std::str::from_utf8(s).ok())
            })
            .flatten()
            .and_then(|s| s.chars().next());
        let c = match (utf8, x) {
            (Some(c), _) => c,
            (None, 0x20..=0x7E | b'\t') => char::from(x),
            (None, 0xC0..=0xFE) if crate::cp1254_char(x).is_alphabetic() => crate::cp1254_char(x),
            _ => '\0',
        };
        if c != '\0' && !c.is_control() {
            run.push(c);
            i += if utf8.is_some() { width } else { 1 };
        } else {
            flush(&mut run, out);
            i += 1;
        }
    }
    flush(&mut run, out);
}

/// Runs of UTF-16, little-endian, at either alignment.
fn wide(b: &[u8], out: &mut String) {
    for start in 0..2 {
        let mut run = String::new();
        for &pair in b.get(start..).unwrap_or_default().as_chunks::<2>().0 {
            let u = u16::from_le_bytes(pair);
            match char::from_u32(u32::from(u)).filter(|&c| wide_letter(u, c)) {
                Some(c) => run.push(c),
                None => flush(&mut run, out),
            }
        }
        flush(&mut run, out);
    }
}

/// A UTF-16 unit taken as text: printable ASCII, or a letter of the Latin,
/// Greek, Cyrillic, Hebrew or Arabic scripts. Units whose high byte ranges
/// wide — CJK's — are what two bytes of anything decode to, and are left.
fn wide_letter(u: u16, c: char) -> bool {
    match u {
        0x20..=0x7E => true,
        0xC0..=0x24F | 0x370..=0x6FF => c.is_alphabetic(),
        _ => false,
    }
}

fn flush(run: &mut String, out: &mut String) {
    let words = run.trim();
    if words.chars().count() >= SHORTEST && words.chars().any(char::is_alphabetic) {
        out.push_str(words);
        out.push('\n');
    }
    run.clear();
}

#[cfg(test)]
mod tests {
    use super::strings;

    #[test]
    fn the_runs_of_text_in_a_file_are_its_words() {
        let mut b = vec![0u8, 1, 2, 0xFF];
        b.extend(b"Hello there");
        b.extend([0, 0, 7]);
        b.extend("Gülşen".as_bytes());
        b.push(0);
        // Windows-1254: "Ayşe Yılmaz".
        b.extend(b"Ay\xFEe Y\xFDlmaz");
        b.extend([0, 9, 0]);
        b.extend("Dosya adı".encode_utf16().flat_map(u16::to_le_bytes));
        b.extend([0, 0, 3, 3, b'a', b'b', 0]);
        let text = strings(b.as_slice(), 1 << 20).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"Hello there"), "{lines:?}");
        assert!(lines.contains(&"Gülşen"), "{lines:?}");
        assert!(lines.contains(&"Ayşe Yılmaz"), "{lines:?}");
        assert!(lines.contains(&"Dosya adı"), "{lines:?}");
        assert!(!lines.contains(&"ab"), "too short to be words");
    }
}
