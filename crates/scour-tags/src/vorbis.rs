//! Vorbis comments, which FLAC, Ogg Vorbis and Opus share, and FLAC's
//! picture block, which they all carry the cover in.

use crate::bytes::{be32, le32};
use crate::info::{Found, put};
use crate::text;

/// A comment block: vendor, then `KEY=value` entries, lengths little-endian.
pub(crate) fn comments(b: &[u8], found: &mut Found) {
    let Some(vendor) = le32(b, 0) else {
        return;
    };
    let mut pos = 4 + vendor as usize;
    let count = le32(b, pos).unwrap_or(0).min(10_000);
    pos += 4;
    for _ in 0..count {
        let Some(len) = le32(b, pos) else {
            return;
        };
        let start = pos + 4;
        let Some(entry) = b.get(start..start + len as usize) else {
            return;
        };
        pos = start + len as usize;
        if let Some(eq) = entry.iter().position(|&x| x == b'=') {
            let key = String::from_utf8_lossy(&entry[..eq]).to_ascii_uppercase();
            comment(&key, &entry[eq + 1..], found);
        }
    }
}

fn comment(key: &str, value: &[u8], found: &mut Found) {
    let info = &mut found.info;
    let v = || String::from_utf8_lossy(value).into_owned();
    match key {
        "TITLE" => put(&mut info.title, &v()),
        "ARTIST" => put(&mut info.artist, &v()),
        "ALBUMARTIST" | "ALBUM ARTIST" => put(&mut found.album_artist, &v()),
        "ALBUM" => put(&mut info.album, &v()),
        "DATE" | "YEAR" => put(&mut info.year, &v()),
        "TRACKNUMBER" => put(&mut info.track, &v()),
        "GENRE" => put(&mut info.genre, &text::genre(&v())),
        "COMMENT" | "DESCRIPTION" => put(&mut info.comment, &v()),
        "LYRICS" | "UNSYNCEDLYRICS" => put(&mut info.lyrics, &v()),
        "METADATA_BLOCK_PICTURE" => {
            if let Some(p) = base64(value).as_deref().and_then(picture) {
                found.pictures.push(p);
            }
        }
        "COVERART" => {
            if let Some(data) = base64(value) {
                found.pictures.push((3, crate::info::picture(data, "")));
            }
        }
        _ => {}
    }
}

/// FLAC's picture block: type, media type, description, four sizes, the image; big-endian.
pub(crate) fn picture(b: &[u8]) -> Option<(u32, crate::Picture)> {
    let kind = be32(b, 0)?;
    let mime_len = be32(b, 4)? as usize;
    let mime = text::single(b.get(8..8 + mime_len)?);
    let at = 8 + mime_len;
    let desc_len = be32(b, at)? as usize;
    let at = at + 4 + desc_len + 16;
    let len = be32(b, at)? as usize;
    let data = b.get(at + 4..at + 4 + len)?;
    (!data.is_empty()).then(|| (kind, crate::info::picture(data.to_vec(), &mime)))
}

/// Standard base64, padding and line breaks ignored; `None` on any other byte.
pub(crate) fn base64(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64(b"aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64(b"aGVs\nbG8").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64(b"a*"), None);
    }
}
