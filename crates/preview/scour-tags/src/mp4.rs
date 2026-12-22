//! MP4, M4A and QuickTime: boxes in boxes. Everything wanted is in `moov`,
//! which is read whole wherever it lies — after the picture data, often.

use crate::bytes::{be16, be32, be64};
use crate::info::{Found, Kind, Stream, put};
use crate::read::Src;
use crate::{lang, text};
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_MOOV: u64 = 64 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let mut pos = 0u64;
    for _ in 0..1024 {
        let h = src.at(pos, 16)?;
        let (head, size) = match be32(&h, 0) {
            Some(1) => (16, be64(&h, 8).unwrap_or(0)),
            Some(0) => (8, src.len - pos),
            Some(n) => (8, u64::from(n)),
            None => break,
        };
        if size < head || h.len() < 8 {
            break;
        }
        if &h[4..8] == b"moov" {
            if size - head <= MAX_MOOV {
                moov(&src.at(pos + head, (size - head) as usize)?, found);
            }
            break;
        }
        pos += size;
    }
    Ok(())
}

/// The boxes in `b`, each as its type and its body.
fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let (head, size) = match be32(b, pos)? {
            1 => (16, usize::try_from(be64(b, pos + 8)?).ok()?),
            0 => (8, b.len() - pos),
            n => (8, n as usize),
        };
        let kind = b.get(pos + 4..pos + 8)?;
        let end = pos.checked_add(size)?.min(b.len());
        let body = b.get(pos + head..end)?;
        pos = end;
        Some((kind, body))
    })
}

fn moov(m: &[u8], found: &mut Found) {
    for (kind, b) in boxes(m) {
        match kind {
            b"mvhd" => {
                if let Some(d) = movie_length(b) {
                    found.info.duration = Some(d);
                }
            }
            b"trak" => track(b, found),
            b"udta" => boxes(b)
                .filter(|(k, _)| *k == b"meta")
                .for_each(|(_, b)| meta(b, found)),
            b"meta" => meta(b, found),
            _ => {}
        }
    }
}

fn movie_length(b: &[u8]) -> Option<Duration> {
    let (scale, len) = if *b.first()? == 1 {
        (be32(b, 20)?, be64(b, 24)?)
    } else {
        (be32(b, 12)?, u64::from(be32(b, 16)?))
    };
    (scale > 0 && len > 0 && len != u64::from(u32::MAX) && len != u64::MAX)
        .then(|| Duration::from_secs_f64(len as f64 / f64::from(scale)))
}

fn track(b: &[u8], found: &mut Found) {
    let (mut size, mut handler, mut language, mut entry) = (None, None, None, None);
    for (kind, c) in boxes(b) {
        match kind {
            // Width and height close the box, 16.16 fixed point.
            b"tkhd" if c.len() >= 8 => {
                let n = c.len();
                size = be32(c, n - 8)
                    .zip(be32(c, n - 4))
                    .map(|(w, h)| (w >> 16, h >> 16));
            }
            b"mdia" => {
                for (k, d) in boxes(c) {
                    match k {
                        b"hdlr" => handler = d.get(8..12),
                        b"mdhd" => language = media_language(d),
                        b"minf" => entry = sample_entry(d),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let kind = match handler {
        Some(b"vide") => Kind::Video,
        Some(b"soun") => Kind::Audio,
        Some(b"sbtl" | b"text" | b"subt" | b"clcp") => Kind::Subtitle,
        _ => return,
    };
    found.info.streams.push(Stream {
        kind,
        codec: entry.map_or_else(String::new, codec),
        language,
        size: size.filter(|&(w, h)| kind == Kind::Video && w > 0 && h > 0),
    });
}

/// The first sample entry's type: minf → stbl → stsd, past its version and count.
fn sample_entry(minf: &[u8]) -> Option<&[u8]> {
    let (_, stbl) = boxes(minf).find(|(k, _)| *k == b"stbl")?;
    let (_, stsd) = boxes(stbl).find(|(k, _)| *k == b"stsd")?;
    stsd.get(12..16)
}

/// Three letters in five bits each, from 0x60.
fn media_language(mdhd: &[u8]) -> Option<String> {
    let at = if *mdhd.first()? == 1 { 32 } else { 20 };
    let x = be16(mdhd, at)?;
    // Below 0x400 it is a Macintosh language number, not a code.
    if x < 0x400 || x == 0x7FFF {
        return None;
    }
    let code: String = [x >> 10, x >> 5, x]
        .iter()
        .map(|c| char::from((c & 31) as u8 + 0x60))
        .collect();
    lang::short(&code)
}

fn codec(entry: &[u8]) -> String {
    let named = match entry {
        b"avc1" | b"avc3" => "H.264",
        b"hvc1" | b"hev1" => "H.265",
        b"dvh1" | b"dvhe" => "Dolby Vision",
        b"av01" => "AV1",
        b"vp09" => "VP9",
        b"vp08" => "VP8",
        b"mp4v" => "MPEG-4",
        b"s263" | b"h263" | b"H263" => "H.263",
        b"apcn" | b"apch" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => "ProRes",
        b"jpeg" | b"mjpa" | b"mjpb" => "Motion JPEG",
        b"mp4a" => "AAC",
        b"ac-3" => "AC-3",
        b"ec-3" => "E-AC-3",
        b"Opus" => "Opus",
        b"fLaC" => "FLAC",
        b"alac" => "ALAC",
        b".mp3" => "MP3",
        b"samr" => "AMR",
        b"sawb" => "AMR-WB",
        b"lpcm" | b"sowt" | b"twos" | b"in24" | b"in32" | b"fl32" => "PCM",
        b"tx3g" => "Timed Text",
        b"wvtt" => "WebVTT",
        b"stpp" => "TTML",
        b"c608" => "CEA-608",
        _ => return String::from_utf8_lossy(entry).trim().to_owned(),
    };
    named.to_owned()
}

/// A metadata box: a full box in MP4, a plain one in QuickTime.
fn meta(b: &[u8], found: &mut Found) {
    let inner = if b.get(4..8) == Some(b"hdlr") {
        b
    } else {
        b.get(4..).unwrap_or(&[])
    };
    boxes(inner)
        .filter(|(k, _)| *k == b"ilst")
        .for_each(|(_, c)| items(c, found));
}

/// iTunes' items, each with a `data` box: a type, a locale, the value.
fn items(b: &[u8], found: &mut Found) {
    for (kind, item) in boxes(b) {
        let Some((_, data)) = boxes(item).find(|(k, _)| *k == b"data") else {
            continue;
        };
        let class = be32(data, 0).unwrap_or(0) & 0xFF_FFFF;
        let value = data.get(8..).unwrap_or(&[]);
        let said = || match class {
            1 => String::from_utf8_lossy(value).into_owned(),
            2 => text::utf16(value, true),
            _ => String::new(),
        };
        let info = &mut found.info;
        match kind {
            b"\xA9nam" => put(&mut info.title, &said()),
            b"\xA9ART" => put(&mut info.artist, &said()),
            b"aART" => put(&mut found.album_artist, &said()),
            b"\xA9alb" => put(&mut info.album, &said()),
            b"\xA9day" => put(&mut info.year, &said()),
            b"\xA9gen" => put(&mut info.genre, &said()),
            b"\xA9cmt" | b"desc" => put(&mut info.comment, &said()),
            b"\xA9lyr" => put(&mut info.lyrics, &said()),
            b"trkn" => {
                if let Some(n) = be16(value, 2).filter(|&n| n > 0) {
                    let total = be16(value, 4).unwrap_or(0);
                    let t = if total > 0 {
                        format!("{n}/{total}")
                    } else {
                        n.to_string()
                    };
                    put(&mut info.track, &t);
                }
            }
            b"gnre" => {
                let n = usize::from(be16(value, 0).unwrap_or(0));
                if let Some(g) = n.checked_sub(1).and_then(|i| text::GENRES.get(i)) {
                    put(&mut info.genre, g);
                }
            }
            b"covr" if !value.is_empty() => {
                found
                    .pictures
                    .push((3, crate::info::picture(value.to_vec(), "")));
            }
            _ => {}
        }
    }
}
