//! Which reader a file's first bytes call for, and the file under them.

use crate::info::{Found, Info, Kind};
use crate::{
    ac3, aiff, amr, ape, asf, au, avi, caf, dsd, dv, flac, flv, id3, mkv, mp4, mpeg, ogg, ps, rm, ts, voc,
    w64, wav,
};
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
    let head = src.at(0, crate::sniff::HEAD)?;
    let is = |i: usize, mark: &[u8]| head.get(i..i + mark.len()) == Some(mark);
    let f = &mut found;
    if is(0, b"ID3") {
        let end = id3::v2(&mut src, 0, f)?;
        after_tag(&mut src, end, f)?;
    } else if is(0, b"fLaC") {
        flac::read(&mut src, 0, f)?;
    } else if is(0, b"OggS") {
        ogg::read(&mut src, f)?;
    } else if is(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        mkv::read(&mut src, f)?;
    } else if (is(0, b"RIFF") || is(0, b"RF64")) && is(8, b"WAVE") {
        wav::read(&mut src, f)?;
    } else if is(0, b"RIFF") && is(8, b"AVI ") {
        avi::read(&mut src, f)?;
    } else if is(0, b"FORM") && (is(8, b"AIFF") || is(8, b"AIFC")) {
        aiff::read(&mut src, f)?;
    } else if is(0, &w64::RIFF) {
        w64::read(&mut src, f)?;
    } else if is(0, &asf::HEADER) {
        asf::read(&mut src, f)?;
    } else if is(0, b"FLV\x01") {
        flv::read(&mut src, f)?;
    } else if is(0, b"#!AMR") {
        amr::read(&mut src, f)?;
    } else if is(0, b".snd") {
        au::read(&mut src, f)?;
    } else if is(0, b"caff") {
        caf::read(&mut src, f)?;
    } else if is(0, b"DSD ") {
        dsd::dsf(&mut src, f)?;
    } else if is(0, b"FRM8") && is(12, b"DSD ") {
        dsd::dff(&mut src, f)?;
    } else if is(0, b".RMF") || is(0, b".ra\xFD") {
        rm::read(&mut src, f)?;
    } else if is(0, b"Creative Voice File\x1A") {
        voc::read(&mut src, f)?;
    } else if ape::starts(&head) {
        ape::read(&mut src, 0, f)?;
    } else if head.get(4..).is_some_and(is_mp4) {
        mp4::read(&mut src, f)?;
    } else if crate::sniff::transport(&head).is_some() {
        ts::read(&mut src, f)?;
    } else if is(0, &[0, 0, 1, 0xBA]) || is(0, &[0, 0, 1, 0xB3]) {
        ps::read(&mut src, f)?;
    } else if is(0, &dv::HEADER) {
        dv::read(&mut src, f)?;
    } else if is(0, &[0x0B, 0x77]) {
        ac3::read(&mut src, f)?;
    } else if mpeg::Frame::parse(&head).is_some() || is_adts(&head) {
        after_tag(&mut src, 0, f)?;
    }
    Ok(found.finish())
}

/// What follows an ID3 tag, or starts a file without one: FLAC, a format
/// [`ape`] reads, or an MPEG or AAC stream with perhaps an APE tag and a
/// version 1 tag at its end.
fn after_tag<R: Read + Seek>(src: &mut Src<R>, at: u64, found: &mut Found) -> io::Result<()> {
    let next = src.at(at, 4)?;
    if next == b"fLaC" {
        return flac::read(src, at, found);
    }
    if ape::starts(&next) {
        return ape::read(src, at, found);
    }
    let v1 = id3::has_v1(src)?;
    let end = if v1 { src.len - 128 } else { src.len };
    if !mpeg::read(src, at, end, found)? && is_adts(&next) {
        found.stream(Kind::Audio, "AAC");
    }
    ape::tag(src, found)?;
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
