//! Sony's Wave64: WAV with GUIDs for chunk names and sizes of eight bytes.

use crate::bytes::{le16, le32, le64};
use crate::info::{Found, Kind};
use crate::read::Src;
use crate::wav;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// The file's first GUID, as stored.
pub(crate) const RIFF: [u8; 16] = [
    b'r', b'i', b'f', b'f', 0x2E, 0x91, 0xCF, 0x11, 0xA5, 0xD6, 0x28, 0xDB, 0x04, 0xC1, 0x00, 0x00,
];
/// Every other GUID's last twelve bytes; their first four are the chunk's name.
const TAIL: [u8; 12] = [
    0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A,
];

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let (mut pos, mut format, mut byte_rate, mut data) = (40u64, None, 0, None);
    for _ in 0..64 {
        let h = src.at(pos, 24)?;
        if h.len() < 24 || h[4..16] != TAIL {
            break;
        }
        let size = le64(&h, 16).unwrap_or(0);
        if size < 24 {
            break;
        }
        match &h[..4] {
            b"fmt " => {
                let d = src.at(pos + 24, 16)?;
                format = le16(&d, 0);
                byte_rate = le32(&d, 8).unwrap_or(0);
            }
            b"data" => data = Some(size - 24),
            _ => {}
        }
        pos += size.div_ceil(8) * 8;
        if pos >= src.len {
            break;
        }
    }
    found.stream(Kind::Audio, wav::codec(format));
    if let Some(bytes) = data
        && byte_rate > 0
    {
        found.info.duration = Some(Duration::from_secs_f64(bytes as f64 / f64::from(byte_rate)));
    }
    Ok(())
}
