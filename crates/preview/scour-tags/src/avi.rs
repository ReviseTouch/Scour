//! AVI: the header list's streams — each one's codec, the picture's size,
//! the film's frames and rate — and an INFO list's tags.

use crate::bytes::le32;
use crate::info::{Found, Kind, Stream};
use crate::read::Src;
use crate::{text, wav};
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_LIST: u64 = 1 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let (mut pos, mut frames, mut micros, mut film) = (12u64, 0u32, 0u32, None);
    for _ in 0..64 {
        let h = src.at(pos, 12)?;
        if h.len() < 8 {
            break;
        }
        let len = u64::from(le32(&h, 4).unwrap_or(0));
        if &h[..4] == b"LIST" && len <= MAX_LIST {
            let list = src.at(pos + 8, len as usize)?;
            match list.get(..4) {
                Some(b"hdrl") => {
                    for (id, d) in chunks(&list[4..]) {
                        match id {
                            b"avih" => {
                                micros = le32(d, 0).unwrap_or(0);
                                frames = le32(d, 16).unwrap_or(0);
                            }
                            b"LIST" if d.starts_with(b"strl") => {
                                if let Some(f) = stream(&d[4..], found) {
                                    film = film.or(Some(f));
                                }
                            }
                            b"LIST" if d.starts_with(b"odml") => {
                                if let Some((_, dmlh)) =
                                    chunks(&d[4..]).find(|(i, _)| *i == b"dmlh")
                                {
                                    frames = frames.max(le32(dmlh, 0).unwrap_or(0));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Some(b"INFO") => wav::info_list(&list[4..], found),
                _ => {}
            }
        }
        pos += 8 + len + (len & 1);
        if pos >= src.len {
            break;
        }
    }
    let secs = match film {
        Some(secs) if secs > 0.0 => secs,
        _ => f64::from(frames) * f64::from(micros) / 1e6,
    };
    if secs > 0.0 {
        found.info.duration = Duration::try_from_secs_f64(secs).ok();
    }
    Ok(())
}

/// A stream's header and format: its codec, and for the picture its size and
/// its length in seconds.
fn stream(b: &[u8], found: &mut Found) -> Option<f64> {
    let (mut strh, mut strf) = (None, None);
    for (id, d) in chunks(b) {
        match id {
            b"strh" => strh = Some(d),
            b"strf" => strf = Some(d),
            _ => {}
        }
    }
    let (h, f) = (strh?, strf.unwrap_or_default());
    match h.get(..4)? {
        b"vids" => {
            let size = le32(f, 4)
                .zip(le32(f, 8))
                .map(|(w, h)| (w, (h as i32).unsigned_abs()))
                .filter(|&(w, h)| w > 0 && h > 0);
            found.info.streams.push(Stream {
                kind: Kind::Video,
                codec: video_codec(f.get(16..20).or(h.get(4..8)).unwrap_or_default()),
                language: None,
                size,
            });
            let (scale, rate, length) = (le32(h, 20)?, le32(h, 24)?, le32(h, 32)?);
            (rate > 0).then(|| f64::from(length) * f64::from(scale) / f64::from(rate))
        }
        b"auds" => {
            found.stream(
                Kind::Audio,
                wav::codec(f.get(..2).map(|c| u16::from_le_bytes([c[0], c[1]]))),
            );
            None
        }
        b"txts" => {
            found.stream(Kind::Subtitle, "Text");
            None
        }
        _ => None,
    }
}

/// The chunks of a list's body, each its id and its data.
fn chunks(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let id = b.get(pos..pos + 4)?;
        let len = le32(b, pos + 4)? as usize;
        let d = b.get(pos + 8..(pos + 8 + len).min(b.len()))?;
        pos += 8 + len + (len & 1);
        Some((id, d))
    })
}

fn video_codec(fourcc: &[u8]) -> String {
    let up: Vec<u8> = fourcc.to_ascii_uppercase();
    match up.as_slice() {
        b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"3IV2" => "MPEG-4".to_owned(),
        b"DIV3" | b"DIV4" | b"MP43" => "DivX 3".to_owned(),
        b"H264" | b"X264" | b"AVC1" => "H.264".to_owned(),
        b"HEVC" | b"H265" | b"HVC1" => "HEVC".to_owned(),
        b"MJPG" | b"AVRN" => "MJPEG".to_owned(),
        b"WMV3" | b"WMV2" | b"WMV1" => "WMV".to_owned(),
        b"MPG2" | b"MPEG" => "MPEG-2".to_owned(),
        b"DVSD" | b"DV25" | b"DV50" => "DV".to_owned(),
        b"HFYU" => "HuffYUV".to_owned(),
        b"CVID" => "Cinepak".to_owned(),
        b"IV50" | b"IV41" | b"IV32" => "Indeo".to_owned(),
        b"MSVC" | b"CRAM" => "Microsoft Video 1".to_owned(),
        [0, 0, 0, 0] => "RGB".to_owned(),
        _ => text::single(fourcc).trim_matches(['\0', ' ']).to_owned(),
    }
}
