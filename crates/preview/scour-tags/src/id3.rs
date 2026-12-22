//! ID3: version 2 (2.2, 2.3, 2.4) at the start of an MP3 or inside a WAV,
//! version 1 in a file's last 128 bytes.

use crate::bytes::{be16, be24, be32, synchsafe};
use crate::info::{Found, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_TAG: u32 = 32 << 20;

/// The tag at `at` read into `found`; where it ends, `at` when there is none.
pub(crate) fn v2<R: Read + Seek>(src: &mut Src<R>, at: u64, found: &mut Found) -> io::Result<u64> {
    let head = src.at(at, 10)?;
    if head.len() < 10 || &head[..3] != b"ID3" {
        return Ok(at);
    }
    let size = synchsafe(&head[6..10]);
    let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
    let end = at + 10 + u64::from(size) + footer;
    if size <= MAX_TAG {
        let body = src.at(at + 10, size as usize)?;
        tag(&head, &body, found);
    }
    Ok(end)
}

/// A whole tag in memory: its ten-byte header, then its body.
pub(crate) fn tagged(b: &[u8], found: &mut Found) {
    if b.len() >= 10 && &b[..3] == b"ID3" {
        let size = (synchsafe(&b[6..10]) as usize).min(b.len() - 10);
        tag(&b[..10], &b[10..10 + size], found);
    }
}

fn tag(head: &[u8], body: &[u8], found: &mut Found) {
    let (major, flags) = (head[3], head[5]);
    if !(2..=4).contains(&major) {
        return;
    }
    let unsynced = flags & 0x80 != 0;
    let body = if unsynced && major < 4 {
        resync(body)
    } else {
        body.to_vec()
    };
    let skip = match (flags & 0x40 != 0, major) {
        (true, 3) => be32(&body, 0).map_or(0, |n| n as usize + 4),
        (true, 4) => synchsafe(body.get(..4).unwrap_or(&[])) as usize,
        _ => 0,
    };
    frames(
        body.get(skip..).unwrap_or(&[]),
        major,
        unsynced && major == 4,
        found,
    );
}

/// Undoes unsynchronisation: a zero after each 0xFF was put there, not written.
fn resync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for (i, &x) in b.iter().enumerate() {
        if !(x == 0 && i > 0 && b[i - 1] == 0xFF) {
            out.push(x);
        }
    }
    out
}

fn frames(b: &[u8], major: u8, all_unsynced: bool, found: &mut Found) {
    let (id_len, head) = if major == 2 { (3, 6) } else { (4, 10) };
    let mut pos = 0;
    while pos + head <= b.len() && b[pos] != 0 {
        let id = &b[pos..pos + id_len];
        let size = match major {
            2 => be24(b, pos + 3),
            3 => be32(b, pos + 4),
            _ => frame_size_v4(&b[pos + 4..pos + 8]),
        }
        .unwrap_or(0) as usize;
        let flags = if major == 2 {
            0
        } else {
            be16(b, pos + 8).unwrap_or(0)
        };
        let start = pos + head;
        let Some(data) = b.get(start..start + size) else {
            break;
        };
        pos = start + size;
        if let Some(data) = content(data, major, flags, all_unsynced) {
            frame(id, &data, found);
        }
    }
}

/// 2.4's sizes are synchsafe, but some writers wrote them plain: a byte with
/// its high bit set says which.
fn frame_size_v4(b: &[u8]) -> Option<u32> {
    if b.iter().any(|x| x & 0x80 != 0) {
        be32(b, 0)
    } else {
        Some(synchsafe(b))
    }
}

/// A frame's own bytes, past what its flags add; compressed and encrypted ones are passed by.
fn content(d: &[u8], major: u8, flags: u16, all_unsynced: bool) -> Option<Vec<u8>> {
    let f = (flags & 0xFF) as u8;
    match major {
        3 if f & 0xC0 != 0 => None,
        3 => Some(d.get(usize::from(f & 0x20 != 0)..)?.to_vec()),
        4 if f & 0x0C != 0 => None,
        4 => {
            let skip = usize::from(f & 0x40 != 0) + if f & 0x01 != 0 { 4 } else { 0 };
            let d = d.get(skip..)?;
            Some(if f & 0x02 != 0 || all_unsynced {
                resync(d)
            } else {
                d.to_vec()
            })
        }
        _ => Some(d.to_vec()),
    }
}

fn frame(id: &[u8], d: &[u8], found: &mut Found) {
    let info = &mut found.info;
    match id {
        b"TIT2" | b"TT2" => put(&mut info.title, &words(d)),
        b"TPE1" | b"TP1" => put(&mut info.artist, &words(d)),
        b"TPE2" | b"TP2" => put(&mut found.album_artist, &words(d)),
        b"TALB" | b"TAL" => put(&mut info.album, &words(d)),
        b"TDRC" | b"TYER" | b"TYE" | b"TDOR" | b"TORY" => put(&mut info.year, &words(d)),
        b"TRCK" | b"TRK" => put(&mut info.track, &words(d)),
        b"TCON" | b"TCO" => put(&mut info.genre, &text::genre(&words(d))),
        b"TLEN" | b"TLE" => {
            if let Ok(ms) = words(d).parse::<u64>()
                && info.duration.is_none()
                && ms > 0
            {
                info.duration = Some(Duration::from_millis(ms));
            }
        }
        b"COMM" | b"COM" => {
            if let Some((desc, said)) = described(d)
                && desc.is_empty()
            {
                put(&mut info.comment, &said);
            }
        }
        b"USLT" | b"ULT" => {
            if let Some((_, said)) = described(d) {
                put(&mut info.lyrics, &said);
            }
        }
        b"APIC" | b"PIC" => {
            if let Some(p) = picture(d, id == b"PIC") {
                found.pictures.push(p);
            }
        }
        _ => {}
    }
}

/// A text frame: its encoding, then one or more values.
fn words(d: &[u8]) -> String {
    match d.split_first() {
        Some((&enc, rest)) => text::values(&text::id3(enc, rest)),
        None => String::new(),
    }
}

/// Where a string in `enc` ends, and where what follows begins.
fn terminated(enc: u8, b: &[u8]) -> (&[u8], &[u8]) {
    let at = if enc == 1 || enc == 2 {
        (0..b.len() / 2)
            .map(|i| i * 2)
            .find(|&i| b[i] == 0 && b[i + 1] == 0)
            .map(|i| (i, i + 2))
    } else {
        b.iter().position(|&x| x == 0).map(|i| (i, i + 1))
    };
    match at {
        Some((end, next)) => (&b[..end], &b[next..]),
        None => (b, &[]),
    }
}

/// A comment or lyrics frame: encoding, language, description, text.
fn described(d: &[u8]) -> Option<(String, String)> {
    let enc = *d.first()?;
    let (desc, rest) = terminated(enc, d.get(4..)?);
    Some((text::id3(enc, desc), text::id3(enc, rest)))
}

/// A picture frame: 2.3 and 2.4 name a media type, 2.2 three letters.
fn picture(d: &[u8], v22: bool) -> Option<(u32, crate::Picture)> {
    let enc = *d.first()?;
    let (mime, rest) = if v22 {
        (text::single(d.get(1..4)?), d.get(4..)?)
    } else {
        let (m, rest) = terminated(0, d.get(1..)?);
        (text::single(m), rest)
    };
    let (&kind, rest) = rest.split_first()?;
    let (_, data) = terminated(enc, rest);
    if mime == "-->" || data.is_empty() {
        return None;
    }
    Some((u32::from(kind), crate::info::picture(data.to_vec(), &mime)))
}

/// Version 1: fixed fields of 30 bytes, for whatever version 2 left empty.
pub(crate) fn v1<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    if src.len < 128 {
        return Ok(());
    }
    let t = src.at(src.len - 128, 128)?;
    if t.len() < 128 || &t[..3] != b"TAG" {
        return Ok(());
    }
    let field = |r: std::ops::Range<usize>| {
        let b = &t[r];
        text::single(&b[..b.iter().position(|&x| x == 0).unwrap_or(b.len())])
    };
    let info = &mut found.info;
    put(&mut info.title, &field(3..33));
    put(&mut info.artist, &field(33..63));
    put(&mut info.album, &field(63..93));
    put(&mut info.year, &field(93..97));
    let numbered = t[125] == 0 && t[126] != 0;
    put(
        &mut info.comment,
        &field(97..if numbered { 125 } else { 127 }),
    );
    if numbered {
        put(&mut info.track, &t[126].to_string());
    }
    if let Some(g) = text::GENRES.get(usize::from(t[127])) {
        put(&mut info.genre, g);
    }
    Ok(())
}

/// Whether the file ends in a version 1 tag, which is not sound.
pub(crate) fn has_v1<R: Read + Seek>(src: &mut Src<R>) -> io::Result<bool> {
    Ok(src.len >= 128 && src.at(src.len - 128, 3)? == b"TAG")
}
