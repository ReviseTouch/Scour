//! Matroska and WebM: EBML elements. The segment's info, tracks and tags
//! come before the clusters or are pointed to by its seek head; the clusters
//! themselves are never read.

use crate::info::{Found, Kind, Stream, put};
use crate::lang;
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const TAGS: u32 = 0x1254_C367;
const CLUSTER: u32 = 0x1F43_B675;
const MAX_ELEMENT: u64 = 16 << 20;

/// An id, its marker kept, and how many bytes it took.
fn id(b: &[u8]) -> Option<(u32, usize)> {
    let len = b.first()?.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    Some((
        b.get(..len)?.iter().fold(0, |n, &x| n << 8 | u32::from(x)),
        len,
    ))
}

/// A size, its marker taken off; `None` within for "unknown", all its bits set.
fn size(b: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut v = u64::from(first) & (0xFF >> len);
    for &x in b.get(1..len)? {
        v = v << 8 | u64::from(x);
    }
    Some(((v != (1u64 << (7 * len)) - 1).then_some(v), len))
}

/// The elements in a master element's body.
fn elements(b: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let (i, il) = id(b.get(pos..)?)?;
        let (s, sl) = size(b.get(pos + il..)?)?;
        let start = pos + il + sl;
        let end = s.map_or(b.len(), |s| start.saturating_add(s as usize).min(b.len()));
        let body = b.get(start..end)?;
        pos = end;
        Some((i, body))
    })
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |n, &x| n << 8 | u64::from(x))
}

fn string(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').to_owned()
}

fn header_at<R: Read + Seek>(
    src: &mut Src<R>,
    pos: u64,
) -> io::Result<Option<(u32, Option<u64>, u64)>> {
    let h = src.at(pos, 12)?;
    let Some((i, il)) = id(&h) else {
        return Ok(None);
    };
    let Some((s, sl)) = h.get(il..).and_then(size) else {
        return Ok(None);
    };
    Ok(Some((i, s, pos + (il + sl) as u64)))
}

#[derive(Default)]
struct Walk {
    seen: Vec<u32>,
    seeks: Vec<(u32, u64)>,
    scale: Option<u64>,
    length: Option<f64>,
}

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let Some((EBML, Some(len), at)) = header_at(src, 0)? else {
        return Ok(());
    };
    let Some((SEGMENT, len, start)) = header_at(src, at + len)? else {
        return Ok(());
    };
    let end = len.map_or(src.len, |l| (start + l).min(src.len));
    let mut walk = Walk::default();
    let mut pos = start;
    for _ in 0..256 {
        // A cluster, or an element of unknown size, ends what can be walked.
        match header_at(src, pos)? {
            Some((i, Some(size), data)) if i != CLUSTER && pos < end => {
                take(src, i, size, data, &mut walk, found)?;
                pos = data + size;
            }
            _ => break,
        }
    }
    for (i, rel) in std::mem::take(&mut walk.seeks) {
        if matches!(i, INFO | TRACKS | TAGS)
            && !walk.seen.contains(&i)
            && let Some((j, Some(size), data)) = header_at(src, start + rel)?
            && j == i
        {
            take(src, i, size, data, &mut walk, found)?;
        }
    }
    if let Some(length) = walk.length.filter(|l| l.is_finite() && *l > 0.0) {
        let ns = length * walk.scale.unwrap_or(1_000_000) as f64;
        found.info.duration = Some(Duration::from_secs_f64(ns / 1e9));
    }
    Ok(())
}

fn take<R: Read + Seek>(
    src: &mut Src<R>,
    i: u32,
    size: u64,
    data: u64,
    walk: &mut Walk,
    found: &mut Found,
) -> io::Result<()> {
    if size > MAX_ELEMENT || !matches!(i, SEEK_HEAD | INFO | TRACKS | TAGS) {
        return Ok(());
    }
    let body = src.at(data, size as usize)?;
    match i {
        SEEK_HEAD => walk.seeks.extend(seek_head(&body)),
        INFO => info(&body, walk, found),
        TRACKS => elements(&body)
            .filter(|(i, _)| *i == 0xAE)
            .for_each(|(_, t)| track(t, found)),
        _ => elements(&body)
            .filter(|(i, _)| *i == 0x7373)
            .for_each(|(_, t)| tag(t, found)),
    }
    walk.seen.push(i);
    Ok(())
}

/// Seek entries: an element's id and where it is from the segment's start.
fn seek_head(b: &[u8]) -> Vec<(u32, u64)> {
    elements(b)
        .filter(|(i, _)| *i == 0x4DBB)
        .filter_map(|(_, seek)| {
            let mut id = None;
            let mut at = None;
            for (i, v) in elements(seek) {
                match i {
                    0x53AB => id = Some(uint(v) as u32),
                    0x53AC => at = Some(uint(v)),
                    _ => {}
                }
            }
            id.zip(at)
        })
        .collect()
}

fn info(b: &[u8], walk: &mut Walk, found: &mut Found) {
    for (i, v) in elements(b) {
        match i {
            0x2A_D7B1 => walk.scale = Some(uint(v)),
            0x4489 => {
                walk.length = match v.len() {
                    4 => v.try_into().ok().map(|x| f64::from(f32::from_be_bytes(x))),
                    8 => v.try_into().ok().map(f64::from_be_bytes),
                    _ => None,
                };
            }
            0x7BA9 => put(&mut found.info.title, &string(v)),
            _ => {}
        }
    }
}

fn track(b: &[u8], found: &mut Found) {
    let (mut kind, mut codec_id, mut size) = (0, String::new(), (0, 0));
    let (mut language, mut bcp47) = (None, None);
    for (i, v) in elements(b) {
        match i {
            0x83 => kind = uint(v),
            0x86 => codec_id = string(v),
            0x22_B59C => language = Some(string(v)),
            0x22_B59D => bcp47 = Some(string(v)),
            0xE0 => {
                for (j, w) in elements(v) {
                    match j {
                        0xB0 => size.0 = uint(w) as u32,
                        0xBA => size.1 = uint(w) as u32,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let kind = match kind {
        1 => Kind::Video,
        2 => Kind::Audio,
        0x11 => Kind::Subtitle,
        _ => return,
    };
    // Matroska's default language is English: a track that names none is.
    let code = bcp47.or(language).unwrap_or_else(|| "eng".to_owned());
    found.info.streams.push(Stream {
        kind,
        codec: codec(&codec_id),
        language: lang::short(&code),
        size: (kind == Kind::Video && size.0 > 0 && size.1 > 0).then_some(size),
    });
}

/// A tag for the whole file — none that names a track, chapter or attachment.
fn tag(b: &[u8], found: &mut Found) {
    let targets_part = elements(b)
        .filter(|(i, _)| *i == 0x63C0)
        .any(|(_, t)| elements(t).any(|(i, _)| matches!(i, 0x63C4..=0x63C6)));
    if targets_part {
        return;
    }
    for (_, simple) in elements(b).filter(|(i, _)| *i == 0x67C8) {
        let (mut name, mut value) = (String::new(), String::new());
        for (i, v) in elements(simple) {
            match i {
                0x45A3 => name = string(v).to_ascii_uppercase(),
                0x4487 => value = string(v),
                _ => {}
            }
        }
        let info = &mut found.info;
        match name.as_str() {
            "TITLE" => put(&mut info.title, &value),
            "ARTIST" | "PERFORMER" => put(&mut info.artist, &value),
            "ALBUM" => put(&mut info.album, &value),
            "DATE_RELEASED" | "DATE_RECORDED" => put(&mut info.year, &value),
            "GENRE" => put(&mut info.genre, &value),
            "COMMENT" | "DESCRIPTION" => put(&mut info.comment, &value),
            _ => {}
        }
    }
}

fn codec(id: &str) -> String {
    let named = match id {
        "V_MPEG4/ISO/AVC" => "H.264",
        "V_MPEGH/ISO/HEVC" => "H.265",
        "V_AV1" => "AV1",
        "V_VP9" => "VP9",
        "V_VP8" => "VP8",
        "V_MPEG1" => "MPEG-1",
        "V_MPEG2" => "MPEG-2",
        "V_THEORA" => "Theora",
        "V_PRORES" => "ProRes",
        "V_MJPEG" => "Motion JPEG",
        "A_OPUS" => "Opus",
        "A_VORBIS" => "Vorbis",
        "A_FLAC" => "FLAC",
        "A_AC3" => "AC-3",
        "A_EAC3" => "E-AC-3",
        "A_TRUEHD" => "TrueHD",
        "A_MPEG/L3" => "MP3",
        "A_MPEG/L2" => "MP2",
        "A_ALAC" => "ALAC",
        "S_TEXT/UTF8" => "SRT",
        "S_TEXT/ASS" | "S_ASS" => "ASS",
        "S_TEXT/SSA" | "S_SSA" => "SSA",
        "S_TEXT/WEBVTT" => "WebVTT",
        "S_HDMV/PGS" => "PGS",
        "S_VOBSUB" => "VobSub",
        "S_DVBSUB" => "DVB",
        _ if id.starts_with("V_MPEG4/") => "MPEG-4",
        _ if id.starts_with("A_AAC") => "AAC",
        _ if id.starts_with("A_DTS") => "DTS",
        _ if id.starts_with("A_PCM") => "PCM",
        _ => return id.to_owned(),
    };
    named.to_owned()
}
