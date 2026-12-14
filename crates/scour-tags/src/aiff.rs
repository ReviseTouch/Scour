//! AIFF and AIFF-C: big-endian chunks — the common chunk's frames and rate,
//! the name, author and annotation chunks, an ID3 tag.

use crate::bytes::{be16, be32, be64};
use crate::id3;
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_CHUNK: u64 = 16 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let compressed = src.at(8, 4)? == b"AIFC";
    let (mut pos, mut codec) = (12u64, None);
    for _ in 0..64 {
        let h = src.at(pos, 8)?;
        if h.len() < 8 {
            break;
        }
        let len = u64::from(be32(&h, 4).unwrap_or(0));
        let body = pos + 8;
        match &h[..4] {
            b"COMM" => {
                let d = src.at(body, 26)?;
                let frames = be32(&d, 2).unwrap_or(0);
                if let Some(rate) = d.get(8..18).and_then(extended)
                    && rate > 0.0
                {
                    let secs = f64::from(frames) / rate;
                    found.info.duration = Duration::try_from_secs_f64(secs).ok();
                }
                codec = Some(if compressed {
                    compression(d.get(18..22).unwrap_or_default())
                } else {
                    "PCM".to_owned()
                });
            }
            b"NAME" | b"AUTH" | b"ANNO" | b"(c) " if len <= MAX_CHUNK => {
                let v = text::single(&src.at(body, len as usize)?);
                let v = v.trim_end_matches('\0');
                let info = &mut found.info;
                match &h[..4] {
                    b"NAME" => put(&mut info.title, v),
                    b"AUTH" => put(&mut info.artist, v),
                    _ => put(&mut info.comment, v),
                }
            }
            b"ID3 " | b"id3 " if len <= MAX_CHUNK => {
                id3::tagged(&src.at(body, len as usize)?, found)
            }
            _ => {}
        }
        pos = body + len + (len & 1);
        if pos >= src.len {
            break;
        }
    }
    found.stream(Kind::Audio, codec.as_deref().unwrap_or("PCM"));
    Ok(())
}

/// An 80-bit IEEE extended number, as AIFF writes its sample rate.
fn extended(b: &[u8]) -> Option<f64> {
    let exp = i32::from(be16(b, 0)? & 0x7FFF);
    let mantissa = be64(b, 2)?;
    (mantissa != 0).then(|| mantissa as f64 * 2f64.powi(exp - 16_383 - 63))
}

/// AIFF-C's compression, by its code: the plain ones are PCM in either order.
fn compression(id: &[u8]) -> String {
    match id {
        b"NONE" | b"sowt" | b"twos" | b"raw " | b"in24" | b"in32" | b"fl32" | b"FL32" | b"fl64"
        | b"FL64" => "PCM".to_owned(),
        b"ulaw" | b"ULAW" => "µ-law".to_owned(),
        b"alaw" | b"ALAW" => "A-law".to_owned(),
        b"ima4" => "IMA ADPCM".to_owned(),
        b"MAC3" | b"MAC6" => "MACE".to_owned(),
        b"GSM " => "GSM".to_owned(),
        b"QDM2" | b"QDMC" => "QDesign".to_owned(),
        _ => text::single(id).trim().to_owned(),
    }
}
