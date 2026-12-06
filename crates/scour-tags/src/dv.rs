//! Raw DV, a camcorder's tape: frames of a fixed size, 625 lines at 25 a
//! second or 525 at 29.97 as the first block says, so the length is the size.

use crate::info::{Found, Kind, Stream};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// A DIF header block's first three bytes.
pub(crate) const HEADER: [u8; 3] = [0x1F, 0x07, 0x00];

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let h = src.at(0, 4)?;
    let pal = h.get(3).is_some_and(|b| b & 0x80 != 0);
    let (frame, per_second, size) = if pal {
        (144_000, 25.0, (720, 576))
    } else {
        (120_000, 30_000.0 / 1001.0, (720, 480))
    };
    found.info.streams.push(Stream {
        kind: Kind::Video,
        codec: "DV".to_owned(),
        language: None,
        size: Some(size),
    });
    found.stream(Kind::Audio, "PCM");
    let frames = src.len / frame;
    if frames > 0 {
        found.info.duration = Some(Duration::from_secs_f64(frames as f64 / per_second));
    }
    Ok(())
}
