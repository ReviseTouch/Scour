//! The lossless and near-lossless formats that tag with APEv2 — Monkey's
//! Audio, WavPack, TTA, Musepack: each one's header for its length, and the
//! APE tag at the end, which an MP3 may carry too.

use crate::bytes::{le16, le32};
use crate::id3;
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_TAG: usize = 16 << 20;
/// WavPack's sample rates by the index its flags carry.
const WAVPACK_RATES: [u32; 15] = [
    6000, 8000, 9600, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 64_000,
    88_200, 96_000, 192_000,
];
const MUSEPACK_RATES: [u32; 4] = [44_100, 48_000, 37_800, 32_000];

/// Whether the bytes at a stream's start are one read here.
pub(crate) fn starts(h: &[u8]) -> bool {
    [&b"MAC "[..], b"wvpk", b"TTA1", b"MPCK", b"MP+"]
        .iter()
        .any(|m| h.starts_with(m))
}

/// The stream that starts at `at`, after any ID3 tag; then the tags at the end.
pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, at: u64, found: &mut Found) -> io::Result<()> {
    let h = src.at(at, 64)?;
    let (codec, samples) = match h.get(..4).unwrap_or_default() {
        b"MAC " => ("Monkey's Audio", monkeys(src, at, &h)?),
        b"wvpk" => ("WavPack", wavpack(&h)),
        b"TTA1" => ("TTA", tta(&h)),
        b"MPCK" => ("Musepack", musepack8(src, at)?),
        _ => ("Musepack", musepack7(&h)),
    };
    found.stream(Kind::Audio, codec);
    if let Some((n, rate)) = samples.filter(|&(_, r)| r > 0) {
        found.info.duration = Some(Duration::from_secs_f64(n as f64 / f64::from(rate)));
    }
    tag(src, found)?;
    if id3::has_v1(src)? {
        id3::v1(src, found)?;
    }
    Ok(())
}

/// Monkey's Audio: a descriptor, then its header, since 3.98; one header before.
fn monkeys<R: Read + Seek>(src: &mut Src<R>, at: u64, h: &[u8]) -> io::Result<Option<(u64, u32)>> {
    let version = le16(h, 4).unwrap_or(0);
    let (per_frame, last, frames, rate) = if version >= 3980 {
        let d = src.at(at + u64::from(le32(h, 8).unwrap_or(0)), 24)?;
        (le32(&d, 4), le32(&d, 8), le32(&d, 12), le32(&d, 20))
    } else {
        let compression = le16(h, 6).unwrap_or(0);
        let per_frame = if version >= 3950 {
            73_728 * 4
        } else if version >= 3900 || (version >= 3800 && compression == 4000) {
            73_728
        } else {
            9216
        };
        (Some(per_frame), le32(h, 28), le32(h, 24), le32(h, 12))
    };
    Ok((|| {
        let (per_frame, last, frames, rate) = (per_frame?, last?, frames?, rate?);
        let n = u64::from(frames.checked_sub(1)?) * u64::from(per_frame) + u64::from(last);
        Some((n, rate))
    })())
}

fn wavpack(h: &[u8]) -> Option<(u64, u32)> {
    let low = le32(h, 12)?;
    if low == u32::MAX {
        return None;
    }
    let n = u64::from(*h.get(11)?) << 32 | u64::from(low);
    let rate = *WAVPACK_RATES.get(((le32(h, 24)? >> 23) & 0xF) as usize)?;
    Some((n, rate))
}

fn tta(h: &[u8]) -> Option<(u64, u32)> {
    Some((u64::from(le32(h, 14)?), le32(h, 10)?))
}

/// Musepack's seventh version: a frame count, and the rate in its flags.
fn musepack7(h: &[u8]) -> Option<(u64, u32)> {
    let frames = le32(h, 4)?;
    let rate = MUSEPACK_RATES[((le32(h, 8)? >> 16) & 3) as usize];
    Some((u64::from(frames) * 1152, rate))
}

/// Musepack's eighth: packets, and the stream header among the first.
fn musepack8<R: Read + Seek>(src: &mut Src<R>, at: u64) -> io::Result<Option<(u64, u32)>> {
    let b = src.at(at + 4, 4096)?;
    let mut pos = 0;
    while let Some(key) = b.get(pos..pos + 2) {
        let Some((size, n)) = varint(&b[pos + 2..]) else {
            break;
        };
        if key == b"SH" {
            let body = &b[pos + 2 + n..];
            let Some((samples, a)) = body.get(5..).and_then(varint) else {
                break;
            };
            let Some((silence, c)) = body.get(5 + a..).and_then(varint) else {
                break;
            };
            let Some(&f) = body.get(5 + a + c) else { break };
            let rate = MUSEPACK_RATES
                .get(usize::from(f >> 5))
                .copied()
                .unwrap_or(0);
            return Ok(Some((samples.saturating_sub(silence), rate)));
        }
        if size < 3 || !key.iter().all(u8::is_ascii_uppercase) {
            break;
        }
        pos += size as usize;
    }
    Ok(None)
}

/// Seven bits a byte, the high bit saying another follows.
fn varint(b: &[u8]) -> Option<(u64, usize)> {
    let mut n = 0u64;
    for (i, &x) in b.iter().take(9).enumerate() {
        n = n << 7 | u64::from(x & 0x7F);
        if x & 0x80 == 0 {
            return Some((n, i + 1));
        }
    }
    None
}

/// An APEv2 tag at the file's end, or before an ID3 version 1 tag there.
pub(crate) fn tag<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let ends = [src.len, src.len.saturating_sub(128)];
    for end in ends {
        let at = end.saturating_sub(32);
        let foot = src.at(at, 32)?;
        if !foot.starts_with(b"APETAGEX") {
            continue;
        }
        let size = le32(&foot, 12).unwrap_or(0) as usize;
        let count = le32(&foot, 16).unwrap_or(0);
        if !(32..=MAX_TAG).contains(&size) {
            return Ok(());
        }
        let items = src.at((at + 32).saturating_sub(size as u64), size - 32)?;
        apply(&items, count, found);
        return Ok(());
    }
    Ok(())
}

fn apply(b: &[u8], count: u32, found: &mut Found) {
    let mut pos = 0;
    for _ in 0..count.min(512) {
        let (Some(len), Some(flags)) = (le32(b, pos), le32(b, pos + 4)) else {
            return;
        };
        let Some(key_len) = b
            .get(pos + 8..)
            .and_then(|k| k.iter().position(|&x| x == 0))
        else {
            return;
        };
        let key = String::from_utf8_lossy(&b[pos + 8..pos + 8 + key_len]).to_ascii_lowercase();
        let start = pos + 8 + key_len + 1;
        let Some(v) = b.get(start..start + len as usize) else {
            return;
        };
        pos = start + len as usize;
        if (flags >> 1) & 3 == 1 {
            // Binary: a cover is its file name, a zero, then its bytes.
            if key.starts_with("cover art")
                && let Some(z) = v.iter().position(|&x| x == 0)
                && z + 1 < v.len()
            {
                let kind = if key.contains("front") { 3 } else { 0 };
                found
                    .pictures
                    .push((kind, crate::info::picture(v[z + 1..].to_vec(), "")));
            }
            continue;
        }
        let v = text::values(&text::single(v));
        let info = &mut found.info;
        match key.as_str() {
            "title" => put(&mut info.title, &v),
            "artist" => put(&mut info.artist, &v),
            "album" => put(&mut info.album, &v),
            "album artist" | "albumartist" => put(&mut found.album_artist, &v),
            "year" | "date" => put(&mut info.year, &v),
            "track" => put(&mut info.track, &v),
            "genre" => put(&mut info.genre, &text::genre(&v)),
            "comment" => put(&mut info.comment, &v),
            "lyrics" | "unsyncedlyrics" => put(&mut info.lyrics, &v),
            _ => {}
        }
    }
}
