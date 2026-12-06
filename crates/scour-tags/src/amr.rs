//! AMR and AMR-WB, a phone's recordings: twenty milliseconds a frame, each
//! frame's length in its first byte, so the frames are counted.

use crate::info::{Found, Kind};
use crate::read::Src;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// Bytes after each frame's first, by its type: narrow band, then wide.
const NARROW: [usize; 16] = [12, 13, 15, 17, 19, 20, 26, 31, 5, 0, 0, 0, 0, 0, 0, 0];
const WIDE: [usize; 16] = [17, 23, 32, 36, 40, 46, 50, 58, 60, 5, 0, 0, 0, 0, 0, 0];
/// Past this the frames are not counted: the length is the size over the first frame's.
const COUNTED: usize = 8 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let wide = src.at(0, 9)? == b"#!AMR-WB\n";
    let (start, sizes) = if wide { (9, &WIDE) } else { (6, &NARROW) };
    found.stream(Kind::Audio, if wide { "AMR-WB" } else { "AMR" });
    let b = src.at(start, COUNTED)?;
    let size = |x: u8| sizes[usize::from((x >> 3) & 0x0F)] + 1;
    let frames = if (src.len - start) as usize <= COUNTED {
        let (mut pos, mut n) = (0, 0u64);
        while let Some(&x) = b.get(pos) {
            pos += size(x);
            n += 1;
        }
        n
    } else {
        b.first().map_or(0, |&x| (src.len - start) / size(x) as u64)
    };
    found.info.duration = Some(Duration::from_millis(frames * 20));
    Ok(())
}
