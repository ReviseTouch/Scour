//! WAV: RIFF chunks — the format, the data's size, an INFO list, an ID3 tag.

use crate::bytes::{le16, le32};
use crate::id3;
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_CHUNK: u64 = 16 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let (mut pos, mut format, mut byte_rate, mut data) = (12u64, None, 0, None);
    for _ in 0..64 {
        let h = src.at(pos, 8)?;
        if h.len() < 8 {
            break;
        }
        let len = u64::from(le32(&h, 4).unwrap_or(0));
        let body = pos + 8;
        match &h[..4] {
            b"fmt " => {
                let d = src.at(body, 16)?;
                format = le16(&d, 0);
                byte_rate = le32(&d, 8).unwrap_or(0);
            }
            // RF64 writes its real size elsewhere and all ones here.
            b"data" => {
                data = Some(if len == u64::from(u32::MAX) {
                    src.len - body
                } else {
                    len
                })
            }
            b"LIST" if len <= MAX_CHUNK => {
                let d = src.at(body, len as usize)?;
                if let Some(list) = d.strip_prefix(b"INFO") {
                    info_list(list, found);
                }
            }
            b"id3 " | b"ID3 " if len <= MAX_CHUNK => {
                id3::tagged(&src.at(body, len as usize)?, found)
            }
            _ => {}
        }
        pos = body + len + (len & 1);
        if pos >= src.len {
            break;
        }
    }
    found.stream(Kind::Audio, codec(format));
    if let Some(bytes) = data
        && byte_rate > 0
    {
        found.info.duration = Some(Duration::from_secs_f64(bytes as f64 / f64::from(byte_rate)));
    }
    Ok(())
}

pub(crate) fn info_list(b: &[u8], found: &mut Found) {
    let mut pos = 0;
    while let (Some(id), Some(len)) = (b.get(pos..pos + 4), le32(b, pos + 4)) {
        let len = len as usize;
        let Some(v) = b.get(pos + 8..pos + 8 + len) else {
            break;
        };
        let v = text::single(&v[..v.iter().position(|&x| x == 0).unwrap_or(v.len())]);
        let info = &mut found.info;
        match id {
            b"INAM" => put(&mut info.title, &v),
            b"IART" => put(&mut info.artist, &v),
            b"IPRD" => put(&mut info.album, &v),
            b"ICRD" => put(&mut info.year, &v),
            b"IGNR" => put(&mut info.genre, &v),
            b"ICMT" => put(&mut info.comment, &v),
            b"ITRK" | b"IPRT" => put(&mut info.track, &v),
            _ => {}
        }
        pos += 8 + len + (len & 1);
    }
}

/// A wave format's code, as WAV and AVI write it.
pub(crate) fn codec(format: Option<u16>) -> &'static str {
    match format {
        Some(1 | 3 | 0xFFFE) => "PCM",
        Some(2 | 0x11) => "ADPCM",
        Some(6) => "A-law",
        Some(7) => "µ-law",
        Some(0x50) => "MP2",
        Some(0x55) => "MP3",
        Some(0xFF | 0x1610) => "AAC",
        Some(0x160 | 0x161) => "WMA",
        Some(0x2000) => "AC-3",
        Some(0x2001) => "DTS",
        _ => "WAV",
    }
}
