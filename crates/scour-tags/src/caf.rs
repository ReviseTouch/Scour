//! Apple's Core Audio Format: the description chunk's rate and format, the
//! packet table's frame count, an information chunk's tags.

use crate::bytes::{be32, be64};
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_CHUNK: u64 = 1 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let mut pos = 8u64;
    let (mut rate, mut format, mut per_packet, mut frames_per, mut data, mut valid) =
        (0.0, [0u8; 4], 0u32, 0u32, None, None);
    for _ in 0..64 {
        let h = src.at(pos, 12)?;
        if h.len() < 12 {
            break;
        }
        let size = be64(&h, 4).unwrap_or(0);
        let body = pos + 12;
        match &h[..4] {
            b"desc" => {
                let d = src.at(body, 32)?;
                rate = be64(&d, 0).map_or(0.0, f64::from_bits);
                format.copy_from_slice(d.get(8..12).unwrap_or(&[0; 4]));
                per_packet = be32(&d, 16).unwrap_or(0);
                frames_per = be32(&d, 20).unwrap_or(0);
            }
            b"pakt" => valid = be64(&src.at(body, 16)?, 8),
            // A size of all ones runs to the file's end; four bytes count edits.
            b"data" => {
                let len = if size == u64::MAX {
                    src.len - body
                } else {
                    size
                };
                data = Some(len.saturating_sub(4));
            }
            b"info" if size <= MAX_CHUNK => info(&src.at(body, size as usize)?, found),
            _ => {}
        }
        if size == u64::MAX {
            break;
        }
        pos = body + size;
        if pos >= src.len {
            break;
        }
    }
    found.stream(Kind::Audio, &codec(&format));
    let frames = match (valid, data) {
        (Some(v), _) if v > 0 => Some(v as f64),
        (_, Some(d)) if per_packet > 0 => {
            Some(d as f64 / f64::from(per_packet) * f64::from(frames_per.max(1)))
        }
        _ => None,
    };
    if let Some(f) = frames
        && rate > 0.0
    {
        found.info.duration = Duration::try_from_secs_f64(f / rate).ok();
    }
    Ok(())
}

/// A count, then that many keys and values, each ending in a zero.
fn info(b: &[u8], found: &mut Found) {
    let mut parts = b.get(4..).unwrap_or_default().split(|&x| x == 0);
    while let (Some(k), Some(v)) = (parts.next(), parts.next()) {
        let v = text::single(v);
        let info = &mut found.info;
        match k {
            b"title" => put(&mut info.title, &v),
            b"artist" => put(&mut info.artist, &v),
            b"album" => put(&mut info.album, &v),
            b"year" | b"recorded date" => put(&mut info.year, &v),
            b"track number" => put(&mut info.track, &v),
            b"genre" => put(&mut info.genre, &v),
            b"comments" => put(&mut info.comment, &v),
            _ => {}
        }
    }
}

fn codec(format: &[u8; 4]) -> String {
    match format {
        b"lpcm" => "PCM".to_owned(),
        b"aac " | b"aach" | b"aacp" => "AAC".to_owned(),
        b"alac" => "ALAC".to_owned(),
        b"ima4" => "IMA ADPCM".to_owned(),
        b".mp3" => "MP3".to_owned(),
        b"ulaw" => "µ-law".to_owned(),
        b"alaw" => "A-law".to_owned(),
        b"opus" => "Opus".to_owned(),
        b"flac" => "FLAC".to_owned(),
        b"samr" => "AMR".to_owned(),
        _ => text::single(format).trim_matches(['\0', ' ']).to_owned(),
    }
}
