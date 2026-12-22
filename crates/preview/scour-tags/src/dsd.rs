//! Direct Stream Digital: Sony's DSF, its sample count and an ID3 tag where
//! its header points; Philips' DSDIFF, its chunks and edited master's title.

use crate::bytes::{be16, be32, be64, le32, le64};
use crate::id3;
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_CHUNK: u64 = 16 << 20;

pub(crate) fn dsf<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let h = src.at(0, 80)?;
    let rate = le32(&h, 56).unwrap_or(0);
    found.stream(Kind::Audio, &name(rate));
    if let Some(n) = le64(&h, 64)
        && rate > 0
    {
        found.info.duration = Duration::try_from_secs_f64(n as f64 / f64::from(rate)).ok();
    }
    if let Some(meta) = le64(&h, 20).filter(|&m| m > 0 && m < src.len) {
        id3::v2(src, meta, found)?;
    }
    Ok(())
}

pub(crate) fn dff<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let (mut pos, mut rate, mut channels, mut bytes, mut dst) = (16u64, 0u32, 0u16, None, None);
    for _ in 0..64 {
        let h = src.at(pos, 12)?;
        if h.len() < 12 {
            break;
        }
        let size = be64(&h, 4).unwrap_or(0);
        let body = pos + 12;
        match &h[..4] {
            b"PROP" if size <= MAX_CHUNK => {
                let d = src.at(body, size as usize)?;
                for (id, c) in chunks(d.get(4..).unwrap_or_default()) {
                    match id {
                        b"FS  " => rate = be32(c, 0).unwrap_or(0),
                        b"CHNL" => channels = be16(c, 0).unwrap_or(0),
                        _ => {}
                    }
                }
            }
            b"DSD " => bytes = Some(size),
            b"DST " => {
                let d = src.at(body, 18)?;
                if &d[..4.min(d.len())] == b"FRTE" {
                    dst = be32(&d, 12).zip(be16(&d, 16));
                }
            }
            b"DIIN" if size <= MAX_CHUNK => {
                for (id, c) in chunks(&src.at(body, size as usize)?) {
                    let len = be32(c, 0).unwrap_or(0) as usize;
                    let v = text::single(c.get(4..4 + len).unwrap_or_default());
                    match id {
                        b"DITI" => put(&mut found.info.title, &v),
                        b"DIAR" => put(&mut found.info.artist, &v),
                        _ => {}
                    }
                }
            }
            b"ID3 " if size <= MAX_CHUNK => id3::tagged(&src.at(body, size as usize)?, found),
            _ => {}
        }
        pos = body + size + (size & 1);
        if pos >= src.len {
            break;
        }
    }
    let codec = if dst.is_some() {
        "DST".to_owned()
    } else {
        name(rate)
    };
    found.stream(Kind::Audio, &codec);
    let secs = match (dst, bytes) {
        (Some((frames, per_second)), _) if per_second > 0 => {
            Some(f64::from(frames) / f64::from(per_second))
        }
        (_, Some(b)) if rate > 0 && channels > 0 => {
            Some(b as f64 * 8.0 / f64::from(channels) / f64::from(rate))
        }
        _ => None,
    };
    found.info.duration = secs.and_then(|s| Duration::try_from_secs_f64(s).ok());
    Ok(())
}

/// DSD by its rate's multiple of a CD's: `DSD64`, `DSD128`.
fn name(rate: u32) -> String {
    match rate {
        r if r > 0 && r % 44_100 == 0 => format!("DSD{}", r / 44_100),
        _ => "DSD".to_owned(),
    }
}

/// DSDIFF's chunks inside another: an id, eight bytes of size, the data.
fn chunks(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let id = b.get(pos..pos + 4)?;
        let len = usize::try_from(be64(b, pos + 4)?).ok()?;
        let d = b.get(pos + 12..(pos + 12).saturating_add(len).min(b.len()))?;
        pos += 12 + len + (len & 1);
        Some((id, d))
    })
}
