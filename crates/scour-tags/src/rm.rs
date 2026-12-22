//! RealMedia: the properties header's length, the content header's title and
//! author, each media header's type and codec; a bare RealAudio file's tags.

use crate::bytes::{be16, be32};
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_HEADER: u64 = 1 << 20;
const AUDIO: [&[u8]; 9] = [
    b"cook", b"atrc", b"sipr", b"28_8", b"dnet", b"raac", b"racp", b"lpcJ", b"ralf",
];

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    if src.at(0, 4)? == b".ra\xFD" {
        let b = src.at(0, 4096)?;
        found.stream(Kind::Audio, &audio_codec(&b));
        return Ok(());
    }
    let mut pos = u64::from(be32(&src.at(0, 8)?, 4).unwrap_or(18));
    for _ in 0..64 {
        let h = src.at(pos, 10)?;
        if h.len() < 10 || &h[..4] == b"DATA" {
            break;
        }
        let size = u64::from(be32(&h, 4).unwrap_or(0));
        if size < 10 {
            break;
        }
        if size <= MAX_HEADER {
            let d = src.at(pos, size as usize)?;
            match &h[..4] {
                b"PROP" => {
                    let ms = be32(&d, 30).unwrap_or(0);
                    if ms > 0 {
                        found.info.duration = Some(Duration::from_millis(u64::from(ms)));
                    }
                }
                b"CONT" => content(&d, found),
                b"MDPR" => media(&d, found),
                _ => {}
            }
        }
        pos += size;
    }
    Ok(())
}

/// Title, author, copyright, comment: each a length in two bytes, then it.
fn content(d: &[u8], found: &mut Found) {
    let mut at = 10;
    for i in 0..4 {
        let Some(len) = be16(d, at).map(usize::from) else {
            return;
        };
        let v = text::single(d.get(at + 2..at + 2 + len).unwrap_or_default());
        match i {
            0 => put(&mut found.info.title, &v),
            1 => put(&mut found.info.artist, &v),
            3 => put(&mut found.info.comment, &v),
            _ => {}
        }
        at += 2 + len;
    }
}

/// A stream: its name, its type, then what its codec wrote.
fn media(d: &[u8], found: &mut Found) {
    let Some(&name_len) = d.get(40) else { return };
    let at = 41 + usize::from(name_len);
    let Some(&mime_len) = d.get(at) else { return };
    let mime = d
        .get(at + 1..at + 1 + usize::from(mime_len))
        .unwrap_or_default();
    let specific = d
        .get(at + 1 + usize::from(mime_len) + 4..)
        .unwrap_or_default();
    if mime.starts_with(b"audio/") {
        found.stream(Kind::Audio, &audio_codec(specific));
    } else if mime.starts_with(b"video/") {
        let vido = specific.windows(4).position(|w| w == b"VIDO");
        let codec = vido.and_then(|v| specific.get(v + 4..v + 8)).map_or_else(
            || "RealVideo".to_owned(),
            |c| match c {
                b"RV10" | b"RV13" => "RealVideo 1".to_owned(),
                b"RV20" => "RealVideo 2".to_owned(),
                b"RV30" => "RealVideo 3".to_owned(),
                b"RV40" => "RealVideo 4".to_owned(),
                b"RV60" => "RealVideo 6".to_owned(),
                _ => text::single(c),
            },
        );
        let size = vido
            .and_then(|v| be16(specific, v + 8).zip(be16(specific, v + 10)))
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| (u32::from(w), u32::from(h)));
        found.info.streams.push(crate::Stream {
            kind: Kind::Video,
            codec,
            language: None,
            size,
        });
    }
}

/// RealAudio's codec, by the four letters its header names it with.
fn audio_codec(b: &[u8]) -> String {
    let found = b.windows(4).find(|w| AUDIO.contains(w));
    match found {
        Some(b"cook") => "Cook".to_owned(),
        Some(b"atrc") => "ATRAC3".to_owned(),
        Some(b"sipr") => "Sipro".to_owned(),
        Some(b"28_8") => "RealAudio 28.8".to_owned(),
        Some(b"dnet") => "AC-3".to_owned(),
        Some(b"raac" | b"racp") => "AAC".to_owned(),
        Some(b"ralf") => "RealAudio Lossless".to_owned(),
        _ => "RealAudio".to_owned(),
    }
}
