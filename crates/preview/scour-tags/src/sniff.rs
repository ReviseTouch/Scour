//! What a file's first bytes say it is — a sound, a film, or neither — where
//! its name cannot say: `.ts` is TypeScript far more often than a broadcast,
//! and a cache keeps its films under no name at all. Only marks no other file
//! starts with are counted; an MPEG frame's sync word is not one.

use crate::info::Kind;

/// How much of a file's head [`media_of`] reads: three transport packets.
pub const HEAD: usize = 3 * 192 + 4;

/// A sound or a film by its first bytes; `None` for anything else.
pub fn media_of(head: &[u8]) -> Option<Kind> {
    let at = |i: usize, mark: &[u8]| head.get(i..i + mark.len()) == Some(mark);
    if transport(head).is_some() {
        return Some(Kind::Video);
    }
    let sound = [
        &b"ID3"[..],
        b"fLaC",
        b"#!AMR",
        b".snd",
        b"caff",
        b"DSD ",
        b"MAC ",
        b"wvpk",
        b"TTA1",
        b"MPCK",
        b"MP+",
        b"Creative Voice File\x1A",
        b".ra\xFD",
    ];
    if sound.iter().any(|m| at(0, m))
        || (at(0, b"RIFF") || at(0, b"RF64")) && at(8, b"WAVE")
        || at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC"))
        || at(0, b"FRM8") && at(12, b"DSD ")
        || at(0, &crate::w64::RIFF)
    {
        return Some(Kind::Audio);
    }
    let film = [
        &[0x1A, 0x45, 0xDF, 0xA3][..],
        b"FLV\x01",
        b".RMF",
        &crate::asf::HEADER,
        &[0, 0, 1, 0xBA],
        &[0, 0, 1, 0xB3],
        &crate::dv::HEADER,
    ];
    if film.iter().any(|m| at(0, m)) || at(0, b"RIFF") && at(8, b"AVI ") {
        return Some(Kind::Video);
    }
    if at(0, b"OggS") {
        return Some(if at(28, b"\x80theora") || at(28, b"\x01video") {
            Kind::Video
        } else {
            Kind::Audio
        });
    }
    if at(4, b"ftyp") {
        return mp4_brand(head.get(8..12)?);
    }
    None
}

/// An MP4's brand: a sound's, a film's, or a picture's, which is neither.
fn mp4_brand(brand: &[u8]) -> Option<Kind> {
    match brand {
        b"M4A " | b"M4B " | b"M4P " | b"F4A " | b"F4B " => Some(Kind::Audio),
        b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" | b"avif" | b"avis"
        | b"crx " | b"jp2 " | b"jpx " => None,
        _ => Some(Kind::Video),
    }
}

/// An MPEG transport stream's packet length and where its first packet
/// starts: 188 bytes, or 192 where a Blu-ray puts a time before each.
pub(crate) fn transport(head: &[u8]) -> Option<(usize, usize)> {
    [(188, 0), (192, 4)]
        .into_iter()
        .find(|&(size, start)| (0..3).all(|k| head.get(start + k * size) == Some(&0x47)))
}

/// [`media_of`] the file at `path`; `None` where it cannot be read.
pub fn sniff(path: &std::path::Path) -> Option<Kind> {
    use std::io::Read;
    let mut head = Vec::with_capacity(HEAD);
    std::fs::File::open(path)
        .ok()?
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .ok()?;
    media_of(&head)
}
