//! Sun's and NeXT's `.au`: a header of six numbers, the data's encoding,
//! rate and channels among them, and a note before the sound.

use crate::bytes::be32;
use crate::info::{Found, Kind, put};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let h = src.at(0, 24)?;
    let (Some(offset), Some(size), Some(encoding), Some(rate), Some(channels)) = (
        be32(&h, 4),
        be32(&h, 8),
        be32(&h, 12),
        be32(&h, 16),
        be32(&h, 20),
    ) else {
        return Ok(());
    };
    let (codec, bits) = match encoding {
        1 => ("µ-law", 8),
        2 => ("PCM", 8),
        3 => ("PCM", 16),
        4 => ("PCM", 24),
        5 | 6 => ("PCM", 32),
        7 => ("PCM", 64),
        23 => ("G.721", 4),
        27 => ("A-law", 8),
        _ => ("AU", 0),
    };
    found.stream(Kind::Audio, codec);
    if offset > 24 && offset <= 4096 {
        let note = src.at(24, offset as usize - 24)?;
        let end = note.iter().position(|&x| x == 0).unwrap_or(note.len());
        put(&mut found.info.comment, &text::single(&note[..end]));
    }
    let data = if size == u32::MAX {
        src.len.saturating_sub(u64::from(offset))
    } else {
        u64::from(size)
    };
    let per_second = u64::from(rate) * u64::from(channels) * bits;
    if per_second > 0 {
        let secs = data as f64 * 8.0 / per_second as f64;
        found.info.duration = Duration::try_from_secs_f64(secs).ok();
    }
    Ok(())
}
