//! Flash video: the `onMetaData` its encoder wrote — length, picture, codecs
//! — and where it wrote none, the first sound and picture tags' codecs and
//! the last tag's time.

use crate::bytes::{be16, be24, be32, be64};
use crate::info::{Found, Kind, Stream};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// How far into the file its first tags are looked for.
const FIRST_TAGS: u64 = 64;
const MAX_TAG: usize = 1 << 20;

#[derive(Default)]
struct Meta {
    duration: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    video: Option<f64>,
    audio: Option<f64>,
}

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let head = src.at(0, 9)?;
    let mut pos = u64::from(be32(&head, 5).unwrap_or(9)) + 4;
    let (mut meta, mut video, mut audio) = (Meta::default(), None, None);
    for _ in 0..FIRST_TAGS {
        let h = src.at(pos, 11)?;
        if h.len() < 11 {
            break;
        }
        let size = be24(&h, 1).unwrap_or(0) as usize;
        let body = src.at(pos + 11, size.min(MAX_TAG))?;
        match h[0] & 0x1F {
            8 if audio.is_none() => audio = body.first().map(|b| f64::from(b >> 4)),
            9 if video.is_none() => video = body.first().map(|b| f64::from(b & 0x0F)),
            18 => script(&body, &mut meta),
            _ => {}
        }
        if audio.is_some() && video.is_some() {
            break;
        }
        pos += 11 + size as u64 + 4;
    }
    if let Some(c) = meta.video.or(video) {
        found.info.streams.push(Stream {
            kind: Kind::Video,
            codec: video_codec(c).to_owned(),
            language: None,
            size: meta
                .width
                .zip(meta.height)
                .filter(|&(w, h)| w >= 1.0 && h >= 1.0)
                .map(|(w, h)| (w as u32, h as u32)),
        });
    }
    if let Some(c) = meta.audio.or(audio) {
        found.stream(Kind::Audio, audio_codec(c));
    }
    let secs = match meta.duration.filter(|d| *d > 0.0) {
        Some(d) => Some(d),
        None => last_time(src)?,
    };
    found.info.duration = secs.and_then(|s| Duration::try_from_secs_f64(s).ok());
    Ok(())
}

/// The time on the file's last tag, which the size before the end points to.
fn last_time<R: Read + Seek>(src: &mut Src<R>) -> io::Result<Option<f64>> {
    let tail = src.at(src.len.saturating_sub(4), 4)?;
    let Some(size) = be32(&tail, 0).filter(|&s| s >= 11) else {
        return Ok(None);
    };
    let h = src.at(src.len.saturating_sub(4 + u64::from(size)), 8)?;
    let Some(ms) = be24(&h, 4) else {
        return Ok(None);
    };
    let ms = ms | u32::from(h[7]) << 24;
    Ok((ms > 0).then(|| f64::from(ms) / 1000.0))
}

/// An AMF0 script tag: a name, then its values; only `onMetaData` is read.
fn script(b: &[u8], meta: &mut Meta) {
    if b.first() != Some(&2) {
        return;
    }
    let Some((name, at)) = string(b, 1) else {
        return;
    };
    if name != b"onMetaData" {
        return;
    }
    let entries = match b.get(at) {
        Some(8) => at + 5,
        Some(3) => at + 1,
        _ => return,
    };
    let mut at = entries;
    for _ in 0..256 {
        let Some((key, next)) = string(b, at) else {
            return;
        };
        if key.is_empty() {
            return;
        }
        let number = (b.get(next) == Some(&0))
            .then(|| be64(b, next + 1).map(f64::from_bits))
            .flatten();
        match key {
            b"duration" => meta.duration = number,
            b"width" => meta.width = number,
            b"height" => meta.height = number,
            b"videocodecid" => meta.video = number,
            b"audiocodecid" => meta.audio = number,
            _ => {}
        }
        match skip(b, next, 0) {
            Some(n) => at = n,
            None => return,
        }
    }
}

/// A short string: its length in two bytes, then it.
fn string(b: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let len = usize::from(be16(b, at)?);
    Some((b.get(at + 2..at + 2 + len)?, at + 2 + len))
}

/// Where the value at `at` ends.
fn skip(b: &[u8], at: usize, depth: u8) -> Option<usize> {
    if depth > 8 {
        return None;
    }
    match *b.get(at)? {
        0 => Some(at + 9),
        1 => Some(at + 2),
        2 => string(b, at + 1).map(|(_, n)| n),
        3 | 8 => {
            let mut p = if b[at] == 8 { at + 5 } else { at + 1 };
            loop {
                let (key, next) = string(b, p)?;
                if key.is_empty() && b.get(next) == Some(&9) {
                    return Some(next + 1);
                }
                p = skip(b, next, depth + 1)?;
            }
        }
        5 | 6 => Some(at + 1),
        10 => {
            let mut p = at + 5;
            for _ in 0..be32(b, at + 1)?.min(1 << 16) {
                p = skip(b, p, depth + 1)?;
            }
            Some(p)
        }
        11 => Some(at + 11),
        12 => Some(at + 5 + be32(b, at + 1)? as usize),
        _ => None,
    }
}

fn video_codec(id: f64) -> &'static str {
    match id as u32 {
        2 => "Sorenson H.263",
        3 => "Screen video",
        4 | 5 => "VP6",
        7 => "H.264",
        12 => "HEVC",
        13 => "AV1",
        _ => "FLV",
    }
}

fn audio_codec(id: f64) -> &'static str {
    match id as u32 {
        0 | 3 => "PCM",
        1 => "ADPCM",
        2 | 14 => "MP3",
        4..=6 => "Nellymoser",
        7 => "A-law",
        8 => "µ-law",
        10 => "AAC",
        11 => "Speex",
        _ => "FLV",
    }
}
