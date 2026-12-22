//! MPEG transport streams — a broadcast's `.ts`, a camera's or a Blu-ray's
//! `.m2ts`: the program tables' streams with their languages, and the length
//! between the first clock in the file and the last.

use crate::bytes::be16;
use crate::info::{Found, Kind, Stream};
use crate::read::Src;
use crate::text;
use std::io::{self, Read, Seek};
use std::time::Duration;

/// How much of each end is read: the tables come within the first, and a
/// clock within each.
const SPAN: usize = 1 << 20;
/// The clock counts 27 million a second, and wraps at 2³³ of its 90 kHz base.
const TICKS: f64 = 27e6;
const WRAP: u64 = (1 << 33) * 300;

pub(crate) fn read<R: Read + Seek>(src: &mut Src<R>, found: &mut Found) -> io::Result<()> {
    let head = src.at(0, SPAN)?;
    let Some((size, start)) = crate::sniff::transport(&head) else {
        return Ok(());
    };
    let Some(pmt) = packets(&head, size, start).find_map(|p| p.section(0).and_then(pat)) else {
        return Ok(());
    };
    let Some((pcr_pid, streams)) =
        packets(&head, size, start).find_map(|p| p.section(pmt).and_then(pmt_streams))
    else {
        return Ok(());
    };
    found.info.streams.extend(streams);
    let first = packets(&head, size, start).find_map(|p| p.clock(pcr_pid));
    let tail_at = src.len.saturating_sub(SPAN as u64);
    let tail = src.at(tail_at, SPAN)?;
    // The tail's packets start where three syncs a packet apart line up.
    let last = (0..size.min(tail.len()))
        .find(|&o| (0..3).all(|k| tail.get(o + k * size) == Some(&0x47)))
        .and_then(|o| {
            packets(&tail, size, o)
                .filter_map(|p| p.clock(pcr_pid))
                .last()
        });
    if let (Some(a), Some(b)) = (first, last) {
        let ticks = if b >= a { b - a } else { b + WRAP - a };
        found.info.duration = Some(Duration::from_secs_f64(ticks as f64 / TICKS));
    }
    Ok(())
}

struct Packet<'a> {
    b: &'a [u8],
}

impl Packet<'_> {
    fn pid(&self) -> u16 {
        be16(self.b, 1).unwrap_or(0) & 0x1FFF
    }

    /// Where its payload starts, after an adaptation field.
    fn payload(&self) -> Option<&[u8]> {
        let control = (self.b[3] >> 4) & 3;
        match control {
            1 => self.b.get(4..),
            3 => self.b.get(5 + usize::from(*self.b.get(4)?)..),
            _ => None,
        }
    }

    /// A table that starts in this packet, on `pid`.
    fn section(&self, pid: u16) -> Option<&[u8]> {
        if self.pid() != pid || self.b[1] & 0x40 == 0 {
            return None;
        }
        let p = self.payload()?;
        let s = p.get(1 + usize::from(*p.first()?)..)?;
        let len = usize::from(be16(s, 1)? & 0x0FFF);
        s.get(..(3 + len).min(s.len()))
    }

    /// The program clock this packet carries, on `pid`.
    fn clock(&self, pid: u16) -> Option<u64> {
        if self.pid() != pid
            || (self.b[3] >> 4) & 2 == 0
            || *self.b.get(4)? < 7
            || self.b[5] & 0x10 == 0
        {
            return None;
        }
        let c = self.b.get(6..12)?;
        let base = u64::from(c[0]) << 25
            | u64::from(c[1]) << 17
            | u64::from(c[2]) << 9
            | u64::from(c[3]) << 1
            | u64::from(c[4] >> 7);
        let ext = u64::from(c[4] & 1) << 8 | u64::from(c[5]);
        Some(base * 300 + ext)
    }
}

fn packets(b: &[u8], size: usize, start: usize) -> impl Iterator<Item = Packet<'_>> {
    // A Blu-ray's last packet has no time after it: 188 bytes are enough.
    (start..)
        .step_by(size)
        .map_while(move |at| b.get(at..at + 188))
        .take_while(|c| c[0] == 0x47)
        .map(|b| Packet { b })
}

/// The program association table: the first program's map.
fn pat(s: &[u8]) -> Option<u16> {
    if s.first() != Some(&0) {
        return None;
    }
    let end = s.len().saturating_sub(4);
    (8..end)
        .step_by(4)
        .find(|&i| be16(s, i).is_some_and(|n| n != 0))
        .and_then(|i| be16(s, i + 2))
        .map(|pid| pid & 0x1FFF)
}

/// A program map: its clock's packets, and its streams.
fn pmt_streams(s: &[u8]) -> Option<(u16, Vec<Stream>)> {
    if s.first() != Some(&2) {
        return None;
    }
    let pcr = be16(s, 8)? & 0x1FFF;
    let info_len = usize::from(be16(s, 10)? & 0x0FFF);
    let end = s.len().saturating_sub(4);
    let mut at = 12 + info_len;
    let mut out = Vec::new();
    while at + 5 <= end {
        let kind = s[at];
        let es_len = usize::from(be16(s, at + 3)? & 0x0FFF);
        let d = s
            .get(at + 5..(at + 5 + es_len).min(end))
            .unwrap_or_default();
        at += 5 + es_len;
        if let Some(stream) = stream(kind, d) {
            out.push(stream);
        }
    }
    Some((pcr, out))
}

/// One stream of a program by its type, and what its descriptors add: the
/// codec a private stream is, its language.
fn stream(kind: u8, d: &[u8]) -> Option<Stream> {
    let mut language = None;
    let mut private = None;
    let mut at = 0;
    while let (Some(&tag), Some(&len)) = (d.get(at), d.get(at + 1)) {
        let body = d.get(at + 2..at + 2 + usize::from(len)).unwrap_or_default();
        match tag {
            0x0A | 0x59 | 0x56 if body.len() >= 3 => {
                language = language.or_else(|| crate::lang::short(&text::single(&body[..3])));
                if tag != 0x0A {
                    private = Some((Kind::Subtitle, if tag == 0x59 { "DVB" } else { "Teletext" }));
                }
            }
            0x6A => private = Some((Kind::Audio, "AC-3")),
            0x7A => private = Some((Kind::Audio, "E-AC-3")),
            0x7B => private = Some((Kind::Audio, "DTS")),
            0x7C => private = Some((Kind::Audio, "AAC")),
            0x05 if body.len() >= 4 => match &body[..4] {
                b"AC-3" => private = Some((Kind::Audio, "AC-3")),
                b"EAC3" => private = Some((Kind::Audio, "E-AC-3")),
                b"Opus" => private = Some((Kind::Audio, "Opus")),
                b"HEVC" => private = Some((Kind::Video, "HEVC")),
                b"VC-1" => private = Some((Kind::Video, "VC-1")),
                _ => {}
            },
            _ => {}
        }
        at += 2 + usize::from(len);
    }
    let (k, codec) = match kind {
        0x01 => (Kind::Video, "MPEG-1"),
        0x02 => (Kind::Video, "MPEG-2"),
        0x10 => (Kind::Video, "MPEG-4"),
        0x1B => (Kind::Video, "H.264"),
        0x24 => (Kind::Video, "HEVC"),
        0x33 => (Kind::Video, "VVC"),
        0xEA => (Kind::Video, "VC-1"),
        0x03 | 0x04 => (Kind::Audio, "MP2"),
        0x0F | 0x11 => (Kind::Audio, "AAC"),
        0x80 => (Kind::Audio, "PCM"),
        0x81 => (Kind::Audio, "AC-3"),
        0x82 | 0x85 | 0x86 => (Kind::Audio, "DTS"),
        0x83 => (Kind::Audio, "TrueHD"),
        0x84 | 0x87 | 0xA1 => (Kind::Audio, "E-AC-3"),
        0x90 => (Kind::Subtitle, "PGS"),
        0x92 => (Kind::Subtitle, "Text"),
        0x06 => private?,
        _ => return None,
    };
    Some(Stream {
        kind: k,
        codec: codec.to_owned(),
        language,
        size: None,
    })
}
