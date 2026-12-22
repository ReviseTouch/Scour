//! A bare Dolby Digital stream, AC-3 or E-AC-3: the first frame's rate and
//! size, and the length the file's size gives at them.

use crate::info::{Found, Kind};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// Kilobits a second by the frame size code's upper five bits.
const KBPS: [u32; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];
const RATES: [u32; 3] = [48_000, 44_100, 32_000];

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let h = src.at(0, 6)?;
    let Some(&b4) = h.get(4) else { return Ok(()) };
    let bsid = h.get(5).map_or(0, |b| b >> 3);
    let secs = if bsid <= 10 {
        found.stream(Kind::Audio, "AC-3");
        KBPS.get(usize::from((b4 & 0x3F) >> 1))
            .map(|k| src.len as f64 * 8.0 / (f64::from(*k) * 1000.0))
    } else {
        found.stream(Kind::Audio, "E-AC-3");
        let frame = ((u64::from(h[2] & 7) << 8 | u64::from(h[3])) + 1) * 2;
        let (rate, blocks) = match b4 >> 6 {
            3 => (
                [24_000, 22_050, 16_000]
                    .get(usize::from((b4 >> 4) & 3))
                    .copied(),
                6,
            ),
            f => (
                RATES.get(usize::from(f)).copied(),
                [1, 2, 3, 6][usize::from((b4 >> 4) & 3)],
            ),
        };
        rate.map(|r| (src.len / frame) as f64 * f64::from(blocks * 256) / f64::from(r))
    };
    found.info.duration = secs
        .filter(|s| *s > 0.0)
        .and_then(|s| Duration::try_from_secs_f64(s).ok());
    Ok(())
}
