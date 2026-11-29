//! Which reader a file's first bytes call for, and the file under them.

use crate::info::{Found, Info, Kind};
use crate::{flac, id3, mkv, mp4, mpeg, ogg, wav};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// A file read by offset: what is asked past its end is not there.
pub(crate) struct Src<R> {
    r: R,
    pub(crate) len: u64,
}

impl<R: Read + Seek> Src<R> {
    pub(crate) fn new(r: R, len: u64) -> Src<R> {
        Src { r, len }
    }

    /// Up to `n` bytes from `at`; fewer at the end.
    pub(crate) fn at(&mut self, at: u64, n: usize) -> io::Result<Vec<u8>> {
        if at >= self.len {
            return Ok(Vec::new());
        }
        let n = n.min(usize::try_from(self.len - at).unwrap_or(usize::MAX));
        self.r.seek(SeekFrom::Start(at))?;
        let mut buf = vec![0; n];
        let mut got = 0;
        while got < n {
            match self.r.read(&mut buf[got..])? {
                0 => break,
                k => got += k,
            }
        }
        buf.truncate(got);
        Ok(buf)
    }
}

/// What the file at `path` says about itself. A file of no kind read here
/// gives an empty [`Info`], not an error.
pub fn read(path: &Path) -> io::Result<Info> {
    let f = File::open(path)?;
    let len = f.metadata()?.len();
    read_from(f, len)
}

/// The same, from anything that reads and seeks, `len` bytes long.
pub fn read_from<R: Read + Seek>(r: R, len: u64) -> io::Result<Info> {
    let mut src = Src { r, len };
    let mut found = Found::default();
    let head = src.at(0, 12)?;
    match head.as_slice() {
        [b'I', b'D', b'3', ..] => {
            let end = id3::v2(&mut src, 0, &mut found)?;
            after_tag(&mut src, end, &mut found)?;
        }
        [b'f', b'L', b'a', b'C', ..] => flac::read(&mut src, 0, &mut found)?,
        [b'O', b'g', b'g', b'S', ..] => ogg::read(&mut src, &mut found)?,
        [0x1A, 0x45, 0xDF, 0xA3, ..] => mkv::read(&mut src, &mut found)?,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E'] => {
            wav::read(&mut src, &mut found)?
        }
        [_, _, _, _, k @ ..] if is_mp4(k) => mp4::read(&mut src, &mut found)?,
        _ if mpeg::Frame::parse(&head).is_some() || is_adts(&head) => {
            after_tag(&mut src, 0, &mut found)?
        }
        _ => {}
    }
    Ok(found.finish())
}

/// What follows an ID3 tag, or starts a file without one: FLAC, or an MPEG or
/// AAC stream with perhaps a version 1 tag at its end.
fn after_tag<R: Read + Seek>(src: &mut Src<R>, at: u64, found: &mut Found) -> io::Result<()> {
    let next = src.at(at, 4)?;
    if next == b"fLaC" {
        return flac::read(src, at, found);
    }
    let v1 = id3::has_v1(src)?;
    let end = if v1 { src.len - 128 } else { src.len };
    if !mpeg::read(src, at, end, found)? && is_adts(&next) {
        found.stream(Kind::Audio, "AAC");
    }
    if v1 {
        id3::v1(src, found)?;
    }
    Ok(())
}

fn is_mp4(kind: &[u8]) -> bool {
    [
        b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"pnot",
    ]
    .iter()
    .any(|k| kind.starts_with(*k))
}

/// AAC in ADTS frames: a sync word with the layer bits clear.
fn is_adts(h: &[u8]) -> bool {
    h.len() >= 2 && h[0] == 0xFF && h[1] & 0xF6 == 0xF0
}
