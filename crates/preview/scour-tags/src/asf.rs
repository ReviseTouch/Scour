//! ASF — WMA, WMV: the header's objects. The file's properties give its
//! length, each stream's properties its codec and picture, the content
//! descriptions its tags and its cover.

use crate::bytes::{le16, le32, le64};
use crate::info::{Found, Kind, Stream, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// The header object's GUID, as the file stores it.
pub(crate) const HEADER: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const FILE: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];
const STREAM: [u8; 16] = [
    0x91, 0x07, 0xDC, 0xB7, 0xB7, 0xA9, 0xCF, 0x11, 0x8E, 0xE6, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];
const CONTENT: [u8; 16] = [
    0x33, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const EXTENDED: [u8; 16] = [
    0x40, 0xA4, 0xD0, 0xD2, 0x07, 0xE3, 0xD2, 0x11, 0x97, 0xF0, 0x00, 0xA0, 0xC9, 0x5E, 0xA8, 0x50,
];
const AUDIO: [u8; 16] = [
    0x40, 0x9E, 0x69, 0xF8, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B,
];
const VIDEO: [u8; 16] = [
    0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B,
];

const MAX_HEADER: u64 = 32 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let head = src.at(0, 30)?;
    let size = le64(&head, 16).unwrap_or(0).min(MAX_HEADER).min(src.len);
    let b = src.at(0, size as usize)?;
    let mut pos = 30;
    while let (Some(guid), Some(len)) = (b.get(pos..pos + 16), le64(&b, pos + 16)) {
        let len = usize::try_from(len).unwrap_or(usize::MAX);
        if len < 24 {
            break;
        }
        let end = pos.saturating_add(len).min(b.len());
        let o = &b[pos..end];
        match guid.try_into().unwrap_or([0; 16]) {
            FILE => {
                let (play, preroll) = (le64(o, 64).unwrap_or(0), le64(o, 80).unwrap_or(0));
                let secs = play as f64 / 1e7 - preroll as f64 / 1e3;
                if secs > 0.0 {
                    found.info.duration = Duration::try_from_secs_f64(secs).ok();
                }
            }
            STREAM => stream(o, found),
            CONTENT => content(o, found),
            EXTENDED => extended(o, found),
            _ => {}
        }
        pos = end;
    }
    Ok(())
}

fn stream(o: &[u8], found: &mut Found) {
    let Some(t) = o.get(78..) else { return };
    match o.get(24..40) {
        Some(g) if g == AUDIO => found.stream(Kind::Audio, audio_codec(le16(t, 0))),
        Some(g) if g == VIDEO => found.info.streams.push(Stream {
            kind: Kind::Video,
            codec: video_codec(t.get(27..31).unwrap_or_default()),
            language: None,
            size: le32(t, 0).zip(le32(t, 4)).filter(|&(w, h)| w > 0 && h > 0),
        }),
        _ => {}
    }
}

/// Title, author, copyright, description, rating: five lengths, then the five.
fn content(o: &[u8], found: &mut Found) {
    let mut at = 34;
    for i in 0..5 {
        let len = usize::from(le16(o, 24 + i * 2).unwrap_or(0));
        let Some(v) = o.get(at..at + len) else { return };
        let v = text::utf16(v, false);
        let v = v.trim_end_matches('\0');
        match i {
            0 => put(&mut found.info.title, v),
            1 => put(&mut found.info.artist, v),
            3 => put(&mut found.info.comment, v),
            _ => {}
        }
        at += len;
    }
}

/// Named values: `WM/AlbumTitle`, `WM/Year`, `WM/Picture` and the rest.
fn extended(o: &[u8], found: &mut Found) {
    let count = le16(o, 24).unwrap_or(0);
    let mut at = 26;
    for _ in 0..count {
        let Some(name_len) = le16(o, at).map(usize::from) else {
            return;
        };
        let Some(name) = o.get(at + 2..at + 2 + name_len) else {
            return;
        };
        let name = text::utf16(name, false);
        let at_type = at + 2 + name_len;
        let (Some(kind), Some(len)) = (le16(o, at_type), le16(o, at_type + 2)) else {
            return;
        };
        let len = usize::from(len);
        let Some(v) = o.get(at_type + 4..at_type + 4 + len) else {
            return;
        };
        at = at_type + 4 + len;
        let value = match kind {
            0 => text::utf16(v, false).trim_end_matches('\0').to_owned(),
            3 => le32(v, 0).map(|n| n.to_string()).unwrap_or_default(),
            5 => le16(v, 0).map(|n| n.to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        let info = &mut found.info;
        match name.trim_end_matches('\0') {
            "WM/AlbumTitle" => put(&mut info.album, &value),
            "WM/AlbumArtist" => put(&mut found.album_artist, &value),
            "WM/Year" => put(&mut info.year, &value),
            "WM/TrackNumber" => put(&mut info.track, &value),
            "WM/Genre" => put(&mut info.genre, &text::genre(&value)),
            "WM/Lyrics" => put(&mut info.lyrics, &value),
            "WM/Picture" if kind == 1 => {
                if let Some(p) = picture(v) {
                    found.pictures.push(p);
                }
            }
            _ => {}
        }
    }
}

/// A picture's type, its data's length, its type and description as
/// zero-ended UTF-16, then its data.
fn picture(v: &[u8]) -> Option<(u32, crate::Picture)> {
    let kind = u32::from(*v.first()?);
    let len = le32(v, 1)? as usize;
    let mut at = 5;
    let mut strings = Vec::new();
    for _ in 0..2 {
        let end = (at..v.len().saturating_sub(1))
            .step_by(2)
            .find(|&i| v[i] == 0 && v[i + 1] == 0)?;
        strings.push(text::utf16(&v[at..end], false));
        at = end + 2;
    }
    let data = v.get(at..at + len)?;
    (!data.is_empty()).then(|| (kind, crate::info::picture(data.to_vec(), &strings[0])))
}

fn audio_codec(id: Option<u16>) -> &'static str {
    match id {
        Some(0x160 | 0x161) => "WMA",
        Some(0x162) => "WMA Pro",
        Some(0x163) => "WMA Lossless",
        Some(0x0A) => "WMA Voice",
        Some(0x55) => "MP3",
        Some(0x01) => "PCM",
        Some(0xFF | 0x1610) => "AAC",
        Some(0x2000) => "AC-3",
        _ => "WMA",
    }
}

fn video_codec(fourcc: &[u8]) -> String {
    match fourcc {
        b"WMV1" | b"WMV2" | b"WMV3" => "WMV".to_owned(),
        b"WMVA" | b"WVC1" => "VC-1".to_owned(),
        b"MP43" | b"MP42" | b"MP4S" | b"M4S2" => "MPEG-4".to_owned(),
        b"H264" | b"h264" | b"AVC1" | b"avc1" => "H.264".to_owned(),
        b"MSS1" | b"MSS2" => "Windows Screen".to_owned(),
        _ => text::single(fourcc).trim_matches(['\0', ' ']).to_owned(),
    }
}
