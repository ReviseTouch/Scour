//! FLAC: `fLaC`, then metadata blocks — stream info, Vorbis comments, pictures.

use crate::bytes::{be24, be32};
use crate::info::{Found, Kind};
use crate::read::Src;
use crate::vorbis;
use std::io::{self, Read, Seek};
use std::time::Duration;

const MAX_BLOCK: u32 = 16 << 20;

/// The blocks after the `fLaC` at `at`.
pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, at: u64, found: &mut Found) -> io::Result<()> {
    found.stream(Kind::Audio, "FLAC");
    let mut pos = at + 4;
    for _ in 0..256 {
        let h = src.at(pos, 4)?;
        if h.len() < 4 {
            break;
        }
        let (last, kind) = (h[0] & 0x80 != 0, h[0] & 0x7F);
        let len = be24(&h, 1).unwrap_or(0);
        if matches!(kind, 0 | 4 | 6) && len <= MAX_BLOCK {
            let d = src.at(pos + 4, len as usize)?;
            block(kind, &d, found);
        }
        pos += 4 + u64::from(len);
        if last {
            break;
        }
    }
    Ok(())
}

/// One block: 0 stream info, 4 comments, 6 a picture.
pub(crate) fn block(kind: u8, d: &[u8], found: &mut Found) {
    match kind {
        0 => {
            if let Some(length) = stream_length(d) {
                found.info.duration = Some(length);
            }
        }
        4 => vorbis::comments(d, found),
        6 => {
            if let Some(p) = vorbis::picture(d) {
                found.pictures.push(p);
            }
        }
        _ => {}
    }
}

/// Stream info: the sample rate in 20 bits at byte 10, the samples in 36 bits at byte 13.
fn stream_length(d: &[u8]) -> Option<Duration> {
    let rate = be24(d, 10)? >> 4;
    let samples = u64::from(d.get(13)? & 0x0F) << 32 | u64::from(be32(d, 14)?);
    (rate > 0 && samples > 0).then(|| Duration::from_secs_f64(samples as f64 / f64::from(rate)))
}
