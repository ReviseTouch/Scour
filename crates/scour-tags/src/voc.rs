//! Creative's `.voc`, a sound card's recordings: blocks of sound, each with
//! its rate and its coding, added up.

use crate::bytes::{le16, le32};
use crate::info::{Found, Kind};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MOST_BLOCKS: usize = 4096;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let mut pos = u64::from(le16(&src.at(20, 2)?, 0).unwrap_or(26));
    // The last sound block's bytes a second, for the continuations after it.
    let (mut secs, mut per_second, mut codec) = (0.0, 0.0, None);
    for _ in 0..MOST_BLOCKS {
        let h = src.at(pos, 16)?;
        let Some(&kind) = h.first() else { break };
        if kind == 0 || h.len() < 4 {
            break;
        }
        let size = u64::from(h[1]) | u64::from(h[2]) << 8 | u64::from(h[3]) << 16;
        let (data, now) = match kind {
            1 => {
                let rate = 1e6 / (256.0 - f64::from(h.get(4).copied().unwrap_or(0)));
                let c = h.get(5).copied().unwrap_or(0);
                codec = codec.or(Some(c));
                (size.saturating_sub(2), Some(rate * bits(c) / 8.0))
            }
            9 => {
                let rate = f64::from(le32(&h, 4).unwrap_or(0));
                let channels = f64::from(h.get(9).copied().unwrap_or(1).max(1));
                let c = le16(&h, 10).unwrap_or(0) as u8;
                codec = codec.or(Some(c));
                let width = f64::from(h.get(8).copied().unwrap_or(8));
                (size.saturating_sub(12), Some(rate * channels * width / 8.0))
            }
            2 => (size, None),
            3 => {
                let samples = f64::from(le16(&h, 4).unwrap_or(0)) + 1.0;
                let rate = 1e6 / (256.0 - f64::from(h.get(6).copied().unwrap_or(0)));
                secs += samples / rate;
                (0, None)
            }
            _ => (0, None),
        };
        if let Some(n) = now {
            per_second = n;
        }
        if per_second > 0.0 {
            secs += data as f64 / per_second;
        }
        pos += 4 + size;
        if pos >= src.len {
            break;
        }
    }
    found.stream(
        Kind::Audio,
        match codec {
            Some(0 | 4) | None => "PCM",
            Some(6) => "A-law",
            Some(7) => "µ-law",
            Some(_) => "ADPCM",
        },
    );
    if secs > 0.0 {
        found.info.duration = Duration::try_from_secs_f64(secs).ok();
    }
    Ok(())
}

/// Bits a sample by the coding a sound block names.
fn bits(codec: u8) -> f64 {
    match codec {
        1 => 4.0,
        2 => 8.0 / 3.0,
        3 => 2.0,
        4 => 16.0,
        _ => 8.0,
    }
}
