//! MPEG program streams — `.mpg`, a DVD's `.vob` — and a bare MPEG video
//! stream: the streams the first packets carry, the picture's size from its
//! sequence header, the length between the first packet's time and the last's.

use crate::bytes::be16;
use crate::info::{Found, Kind, Stream};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

const SPAN: usize = 1 << 20;
const MOST_STREAMS: usize = 32;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let head = src.at(0, SPAN)?;
    let (mut ids, mut size, mut mpeg2) = (Vec::new(), None, false);
    for at in starts(&head) {
        let code = head[at + 3];
        match code {
            0xB3 if size.is_none() => {
                let b = &head[at..];
                size = b.get(4..7).map(|s| {
                    let w = u32::from(s[0]) << 4 | u32::from(s[1] >> 4);
                    let h = u32::from(s[1] & 0x0F) << 8 | u32::from(s[2]);
                    (w, h)
                });
            }
            // A sequence extension: the picture is MPEG-2's.
            0xB5 if head.get(at + 4).is_some_and(|b| b >> 4 == 1) => mpeg2 = true,
            0xC0..=0xEF | 0xBD if ids.len() < MOST_STREAMS && packet(&head[at..]) => {
                let id = match code {
                    0xBD => sub_stream(&head[at..]).map(|s| 0xBD00 | u16::from(s)),
                    _ => Some(u16::from(code)),
                };
                if let Some(id) = id
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
            _ => {}
        }
    }
    let bare = head.starts_with(&[0, 0, 1, 0xB3]);
    if bare && !ids.iter().any(|i| (0xE0..=0xEF).contains(i)) {
        ids.insert(0, 0xE0);
    }
    for id in ids {
        let (kind, codec) = match id {
            0xE0..=0xEF => (Kind::Video, if mpeg2 { "MPEG-2" } else { "MPEG-1" }),
            0xC0..=0xDF => (Kind::Audio, "MP2"),
            0xBD20..=0xBD3F => (Kind::Subtitle, "VobSub"),
            0xBD80..=0xBD87 => (Kind::Audio, "AC-3"),
            0xBD88..=0xBD8F => (Kind::Audio, "DTS"),
            0xBDA0..=0xBDA7 => (Kind::Audio, "PCM"),
            _ => continue,
        };
        found.info.streams.push(Stream {
            kind,
            codec: codec.to_owned(),
            language: None,
            size: (kind == Kind::Video).then_some(size).flatten(),
        });
    }
    if bare {
        return Ok(());
    }
    // The packets' presentation times, as a player counts; the packs'
    // clocks, which run ahead of them by the time to fill the buffers, where
    // no packet says.
    let tail = src.at(src.len.saturating_sub(SPAN as u64), SPAN)?;
    let span = |time: fn(&[u8]) -> Option<u64>| {
        let first = starts(&head).filter_map(|at| time(&head[at..])).min();
        let last = starts(&tail).filter_map(|at| time(&tail[at..])).max();
        first.zip(last).filter(|(a, b)| b > a).map(|(a, b)| b - a)
    };
    if let Some(ticks) = span(pts).or_else(|| span(clock)) {
        found.info.duration = Some(Duration::from_secs_f64(ticks as f64 / 90_000.0));
    }
    Ok(())
}

/// Where each start code — `00 00 01` and its byte — begins.
fn starts(b: &[u8]) -> impl Iterator<Item = usize> + '_ {
    (0..b.len().saturating_sub(4)).filter(move |&i| b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1)
}

/// A pack header's clock at 90 kHz, as MPEG-2 or MPEG-1 lays it out.
fn clock(b: &[u8]) -> Option<u64> {
    if b.get(3) != Some(&0xBA) {
        return None;
    }
    let s: Vec<u64> = b.get(4..9)?.iter().map(|&x| u64::from(x)).collect();
    Some(if s[0] >> 6 == 1 {
        ((s[0] >> 3) & 7) << 30
            | (s[0] & 3) << 28
            | s[1] << 20
            | (s[2] >> 3) << 15
            | (s[2] & 3) << 13
            | s[3] << 5
            | s[4] >> 3
    } else if s[0] >> 4 == 2 {
        ((s[0] >> 1) & 7) << 30 | s[1] << 22 | (s[2] >> 1) << 15 | s[3] << 7 | s[4] >> 1
    } else {
        return None;
    })
}

/// A packet's presentation time at 90 kHz, after MPEG-2's header flags or
/// MPEG-1's stuffing and buffer size.
fn pts(b: &[u8]) -> Option<u64> {
    if !matches!(b.get(3)?, 0xC0..=0xEF | 0xBD) || !packet(b) {
        return None;
    }
    let at = if b[6] & 0xC0 == 0x80 {
        if b.get(7)? & 0x80 == 0 {
            return None;
        }
        9
    } else {
        let mut i = 6;
        while b.get(i) == Some(&0xFF) && i < 22 {
            i += 1;
        }
        if b.get(i)? & 0xC0 == 0x40 {
            i += 2;
        }
        if b.get(i)? & 0xE0 != 0x20 {
            return None;
        }
        i
    };
    let t: Vec<u64> = b.get(at..at + 5)?.iter().map(|&x| u64::from(x)).collect();
    Some(((t[0] >> 1) & 7) << 30 | t[1] << 22 | (t[2] >> 1) << 15 | t[3] << 7 | t[4] >> 1)
}

/// A start code that begins a packet: a length, then what MPEG-2's header or
/// MPEG-1's can start with. Compressed sound can hold the code by chance.
fn packet(b: &[u8]) -> bool {
    be16(b, 4).is_some_and(|n| n > 0)
        && b.get(6).is_some_and(|&x| {
            x & 0xC0 == 0x80
                || x == 0xFF
                || x & 0xC0 == 0x40
                || x >> 4 == 2
                || x >> 4 == 3
                || x == 0x0F
        })
}

/// A DVD's private stream: the byte after its packet's header says which.
fn sub_stream(b: &[u8]) -> Option<u8> {
    be16(b, 4).filter(|&n| n > 3)?;
    if b.get(6)? & 0xC0 != 0x80 {
        return None;
    }
    b.get(9 + usize::from(*b.get(8)?)).copied()
}
