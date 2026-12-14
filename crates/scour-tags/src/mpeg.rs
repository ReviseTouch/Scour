//! An MPEG audio stream's length, from its first frame: the frame count a
//! Xing, Info or VBRI header gives, or the stream's size at the first frame's
//! bit rate.

use crate::bytes::be32;
use crate::info::{Found, Kind};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// Kilobits a second by bit-rate index: MPEG-1 layers I, II, III, then MPEG-2 layer I, II and III.
const RATES: [[u16; 15]; 5] = [
    [
        0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    mpeg1: bool,
    layer: u8,
    kbps: u32,
    rate: u32,
    mono: bool,
    len: usize,
}

impl Frame {
    pub(crate) fn parse(h: &[u8]) -> Option<Frame> {
        if h.len() < 4 || h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
            return None;
        }
        let version = (h[1] >> 3) & 3;
        let layer = 4 - ((h[1] >> 1) & 3);
        let (bi, si) = (usize::from(h[2] >> 4), usize::from((h[2] >> 2) & 3));
        if version == 1 || layer == 4 || bi == 0 || bi == 15 || si == 3 {
            return None;
        }
        let mpeg1 = version == 3;
        let table = if mpeg1 {
            layer - 1
        } else {
            3 + u8::from(layer > 1)
        };
        let kbps = u32::from(RATES[usize::from(table)][bi]);
        let rate = [44_100, 48_000, 32_000][si] >> [2, 0, 1, 0][usize::from(version)];
        let pad = u32::from((h[2] >> 1) & 1);
        let len = match (layer, mpeg1) {
            (1, _) => (12 * kbps * 1000 / rate + pad) * 4,
            (3, false) => 72 * kbps * 1000 / rate + pad,
            _ => 144 * kbps * 1000 / rate + pad,
        };
        Some(Frame {
            mpeg1,
            layer,
            kbps,
            rate,
            mono: h[3] >> 6 == 3,
            len: len as usize,
        })
    }

    fn samples(&self) -> u64 {
        match (self.layer, self.mpeg1) {
            (1, _) => 384,
            (3, false) => 576,
            _ => 1152,
        }
    }

    fn codec(&self) -> &'static str {
        ["MP1", "MP2", "MP3"][usize::from(self.layer - 1)]
    }
}

/// The first frame at or after `at` that another frame follows.
fn first(b: &[u8]) -> Option<(usize, Frame)> {
    (0..b.len().saturating_sub(4)).find_map(|i| {
        let f = Frame::parse(&b[i..])?;
        match b.get(i + f.len..) {
            Some(next) if next.len() >= 4 => Frame::parse(next).map(|_| (i, f)),
            _ => Some((i, f)),
        }
    })
}

/// The stream from `at` to `end`: its codec, and its length when that is told or can be counted.
pub(crate) fn read<R: Read + Seek>(
    src: &mut Src<R>,
    at: u64,
    end: u64,
    found: &mut Found,
) -> io::Result<bool> {
    let b = src.at(at, 64 << 10)?;
    let Some((off, f)) = first(&b) else {
        return Ok(false);
    };
    found.stream(Kind::Audio, f.codec());
    let side = match (f.mpeg1, f.mono) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let frames =
        [off + 4 + side, off + 4 + 32]
            .into_iter()
            .find_map(|x| match b.get(x..x + 4)? {
                b"Xing" | b"Info" if be32(&b, x + 4)? & 1 != 0 => be32(&b, x + 8),
                b"VBRI" => be32(&b, x + 14),
                _ => None,
            });
    // A counted length overrules a tag's; an estimate only fills a gap.
    match frames {
        Some(n) if n > 0 && f.rate > 0 => {
            let secs = n as f64 * f.samples() as f64 / f64::from(f.rate);
            found.info.duration = Duration::try_from_secs_f64(secs).ok();
        }
        _ if found.info.duration.is_none() && f.kbps > 0 => {
            let bytes = end.saturating_sub(at + off as u64);
            let secs = bytes as f64 * 8.0 / (f64::from(f.kbps) * 1000.0);
            found.info.duration = Duration::try_from_secs_f64(secs).ok();
        }
        _ => {}
    }
    Ok(true)
}
