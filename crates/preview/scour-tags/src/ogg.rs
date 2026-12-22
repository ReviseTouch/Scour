//! Ogg: pages that carry packets. The first stream's first packet says what it
//! is, its second holds the comments; its last page's position gives the length.

use crate::bytes::{be24, le16, le32, le64};
use crate::info::{Found, Kind};
use crate::read::Src;
use crate::{flac, vorbis};
use std::io::{self, Read, Seek};
use std::time::Duration;

/// The comment packet may carry a cover; past this it is left.
const MAX_PACKETS: usize = 16 << 20;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let Some((serial, packets)) = first_packets(src)? else {
        return Ok(());
    };
    let Some(head) = packets.first() else {
        return Ok(());
    };
    let (kind, codec, rate, skip) = match head.as_slice() {
        [1, b'v', b'o', b'r', b'b', b'i', b's', ..] => (Kind::Audio, "Vorbis", le32(head, 12), 0),
        [b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', ..] => (
            Kind::Audio,
            "Opus",
            Some(48_000),
            le16(head, 10).unwrap_or(0),
        ),
        [0x7F, b'F', b'L', b'A', b'C', ..] => {
            (Kind::Audio, "FLAC", be24(head, 27).map(|r| r >> 4), 0)
        }
        [b'S', b'p', b'e', b'e', b'x', ..] => (Kind::Audio, "Speex", le32(head, 36), 0),
        [0x80, b't', b'h', b'e', b'o', b'r', b'a', ..] => (Kind::Video, "Theora", None, 0),
        _ => return Ok(()),
    };
    found.stream(kind, codec);
    if kind == Kind::Video
        && let (Some(w), Some(h)) = (be24(head, 14), be24(head, 17))
        && let Some(s) = found.info.streams.last_mut()
    {
        s.size = Some((w, h));
    }
    if let Some(c) = packets.get(1) {
        match c.as_slice() {
            [3, b'v', b'o', b'r', b'b', b'i', b's', rest @ ..]
            | [0x81, b't', b'h', b'e', b'o', b'r', b'a', rest @ ..]
            | [b'O', b'p', b'u', b's', b'T', b'a', b'g', b's', rest @ ..] => {
                vorbis::comments(rest, found)
            }
            [kind, _, _, _, rest @ ..] if codec == "FLAC" => flac::block(kind & 0x7F, rest, found),
            rest if codec == "Speex" => vorbis::comments(rest, found),
            _ => {}
        }
    }
    if let Some(rate) = rate.filter(|&r| r > 0)
        && let Some(end) = last_position(src, serial)?
    {
        let samples = end.saturating_sub(u64::from(skip));
        found.info.duration = Some(Duration::from_secs_f64(samples as f64 / f64::from(rate)));
    }
    Ok(())
}

/// The first two packets of the first stream, and its serial number.
fn first_packets<R: Read + Seek>(src: &mut Src<R>) -> io::Result<Option<(u32, Vec<Vec<u8>>)>> {
    let (mut pos, mut serial, mut total) = (0u64, None, 0usize);
    let (mut packets, mut current) = (Vec::new(), Vec::new());
    while packets.len() < 2 && total < MAX_PACKETS {
        let h = src.at(pos, 27)?;
        if h.len() < 27 || &h[..4] != b"OggS" {
            break;
        }
        let table = src.at(pos + 27, usize::from(h[26]))?;
        let body_len: usize = table.iter().map(|&s| usize::from(s)).sum();
        let here = le32(&h, 14);
        let body_at = pos + 27 + table.len() as u64;
        pos = body_at + body_len as u64;
        if serial.is_none() {
            serial = here;
        }
        if here != serial {
            continue;
        }
        let body = src.at(body_at, body_len)?;
        total += body.len();
        let mut off = 0;
        for &seg in &table {
            let seg = usize::from(seg);
            current.extend_from_slice(body.get(off..off + seg).unwrap_or(&[]));
            off += seg;
            if seg < 255 {
                packets.push(std::mem::take(&mut current));
                if packets.len() == 2 {
                    break;
                }
            }
        }
    }
    Ok(serial.map(|s| (s, packets)))
}

/// The granule position of the stream's last page, in its last 64 KiB.
fn last_position<R: Read + Seek>(src: &mut Src<R>, serial: u32) -> io::Result<Option<u64>> {
    let from = src.len.saturating_sub(64 << 10);
    let tail = src.at(from, (src.len - from) as usize)?;
    let found = tail
        .windows(4)
        .enumerate()
        .rev()
        .filter(|(_, w)| *w == b"OggS")
        .find_map(|(i, _)| {
            let granule = le64(&tail, i + 6)?;
            (le32(&tail, i + 14)? == serial && granule != u64::MAX).then_some(granule)
        });
    Ok(found)
}
