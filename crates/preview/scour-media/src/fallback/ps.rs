//! Pure-Rust MPEG-1 Program Stream (`.mpg`, `.mpeg`) and bare MPEG-1 video
//! elementary stream demuxer.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::time::Duration;

use super::adec::AudioDec;
use super::demux::{PacketKind, RawPacket, VideoTrack};
use super::vdec::VideoCodec;

const CHUNK: usize = 32 * 1024;
const TAIL_SCAN: u64 = 512 * 1024;
const MAX_START_SCAN: usize = 4 << 20;

fn secs_dur(secs: f64) -> Duration {
    Duration::try_from_secs_f64(secs).unwrap_or(Duration::ZERO)
}

pub(super) struct PsDemux {
    file: BufReader<File>,
    file_len: u64,
    bare_es: bool,
    first_pts: Option<u64>,
    last_pts: Duration,
    frame_idx: u64,
    pub(super) video: Option<VideoTrack>,
    pub(super) audio: Option<AudioDec>,
    pub(super) duration: Option<Duration>,
}

impl PsDemux {
    pub(super) fn open(mut file: File) -> Option<Self> {
        let file_len = file.metadata().ok()?.len();
        if file_len < 16 {
            return None;
        }
        let mut head = [0u8; 64 * 1024];
        let n = file.read(&mut head).ok()?;
        let buf = &head[..n];
        let bare_es = buf.starts_with(&[0, 0, 1, 0xb3]);
        let is_ps = buf.starts_with(&[0, 0, 1, 0xba]);
        if !bare_es && !is_ps {
            return None;
        }
        let (size, fps) = scan_seq_header(buf).unwrap_or((None, 25.0));
        // MPEG-2 Video carries a `sequence_extension` (`00 00 01 B5`, id `1`)
        // right after `00 00 01 B3`; `plmpeg` decodes MPEG-1 only.
        if is_mpeg2_video(buf) {
            return None;
        }
        let has_audio = !bare_es && has_audio_pes(buf);
        let first_pts = if bare_es { None } else { find_first_pts(buf) };
        let duration = if !bare_es {
            estimate_ps_duration(&mut file, file_len, first_pts)
        } else {
            None
        };
        file.seek(SeekFrom::Start(0)).ok()?;
        Some(Self {
            file: BufReader::with_capacity(64 * 1024, file),
            file_len,
            bare_es,
            first_pts,
            last_pts: Duration::ZERO,
            frame_idx: 0,
            video: Some(VideoTrack {
                codec: VideoCodec::Mpeg1,
                extra: Vec::new(),
                size,
                fps,
            }),
            audio: has_audio.then(AudioDec::mpeg_audio).flatten(),
            duration,
        })
    }

    pub(super) fn next_packet(&mut self) -> Option<RawPacket> {
        if self.bare_es {
            let mut buf = vec![0u8; CHUNK];
            let n = self.file.read(&mut buf).ok()?;
            if n == 0 {
                return None;
            }
            buf.truncate(n);
            let fps = self.video.as_ref().map_or(25.0, |v| v.fps.max(1.0));
            let pictures = count_picture_starts(&buf);
            let pts = secs_dur(self.frame_idx as f64 / fps);
            self.frame_idx += pictures.max(1);
            return Some(RawPacket {
                kind: PacketKind::Video,
                pts,
                data: buf,
            });
        }
        loop {
            let code = next_start_code(&mut self.file)?;
            match code {
                0xb9 => return None,
                0xba => skip_pack_header(&mut self.file)?,
                0xbb | 0xbc | 0xbe | 0xbf => skip_sized_pes(&mut self.file)?,
                0xe0..=0xef => {
                    let (pts_90k, data) = read_pes_payload(&mut self.file)?;
                    if data.is_empty() {
                        continue;
                    }
                    let pts = self.pts_to_duration(pts_90k);
                    return Some(RawPacket {
                        kind: PacketKind::Video,
                        pts,
                        data,
                    });
                }
                0xc0..=0xdf => {
                    let (pts_90k, data) = read_pes_payload(&mut self.file)?;
                    if self.audio.is_none() || data.is_empty() {
                        continue;
                    }
                    let pts = self.pts_to_duration(pts_90k);
                    return Some(RawPacket {
                        kind: PacketKind::Audio,
                        pts,
                        data,
                    });
                }
                _ => {}
            }
        }
    }

    pub(super) fn seek(&mut self, to: Duration) -> Duration {
        if let Some(dur) = self.duration.filter(|d| !d.is_zero()) {
            let frac = (to.as_secs_f64() / dur.as_secs_f64()).clamp(0.0, 0.99);
            let off = (self.file_len as f64 * frac) as u64;
            if self.file.seek(SeekFrom::Start(off)).is_ok() {
                self.last_pts = to;
                let fps = self.video.as_ref().map_or(25.0, |v| v.fps.max(1.0));
                self.frame_idx = (to.as_secs_f64() * fps) as u64;
                return to;
            }
        }
        let _ = self.file.seek(SeekFrom::Start(0));
        self.last_pts = Duration::ZERO;
        self.frame_idx = 0;
        Duration::ZERO
    }

    fn pts_to_duration(&mut self, pts_90k: Option<u64>) -> Duration {
        if let Some(raw) = pts_90k {
            let base = *self.first_pts.get_or_insert(raw);
            let ticks = raw.saturating_sub(base);
            self.last_pts = secs_dur(ticks as f64 / 90_000.0);
        }
        self.last_pts
    }
}

fn scan_seq_header(buf: &[u8]) -> Option<(Option<(u32, u32)>, f64)> {
    const RATES: [f64; 9] = [0.0, 23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
    for i in 0..buf.len().saturating_sub(8) {
        if buf[i..i + 4] == [0, 0, 1, 0xb3] {
            let w = (u32::from(buf[i + 4]) << 4) | (u32::from(buf[i + 5]) >> 4);
            let h = (u32::from(buf[i + 5] & 0x0f) << 8) | u32::from(buf[i + 6]);
            let rate_code = usize::from(buf[i + 7] & 0x0f);
            let fps = RATES
                .get(rate_code)
                .copied()
                .filter(|&r| r > 0.0)
                .unwrap_or(25.0);
            let size = (w > 0 && h > 0).then_some((w, h));
            return Some((size, fps));
        }
    }
    None
}

fn is_mpeg2_video(buf: &[u8]) -> bool {
    for i in 0..buf.len().saturating_sub(5) {
        if buf[i..i + 4] == [0, 0, 1, 0xb5] && (buf[i + 4] >> 4) == 1 {
            return true;
        }
    }
    false
}

fn has_audio_pes(buf: &[u8]) -> bool {
    buf.windows(4)
        .any(|w| w[0] == 0 && w[1] == 0 && w[2] == 1 && (0xc0..=0xdf).contains(&w[3]))
}

fn count_picture_starts(buf: &[u8]) -> u64 {
    buf.windows(4).filter(|w| **w == [0, 0, 1, 0x00]).count() as u64
}

fn find_first_pts(buf: &[u8]) -> Option<u64> {
    for i in 0..buf.len().saturating_sub(14) {
        if buf[i] == 0
            && buf[i + 1] == 0
            && buf[i + 2] == 1
            && ((0xe0..=0xef).contains(&buf[i + 3]) || (0xc0..=0xdf).contains(&buf[i + 3]))
            && let Some(pts) = parse_pes_pts(&buf[i + 6..])
        {
            return Some(pts);
        }
    }
    None
}

fn estimate_ps_duration(file: &mut File, file_len: u64, first: Option<u64>) -> Option<Duration> {
    let first = first?;
    let start = file_len.saturating_sub(TAIL_SCAN);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = vec![0u8; (file_len - start) as usize];
    file.read_exact(&mut tail).ok()?;
    let mut last = None;
    for i in 0..tail.len().saturating_sub(14) {
        if tail[i] == 0
            && tail[i + 1] == 0
            && tail[i + 2] == 1
            && ((0xe0..=0xef).contains(&tail[i + 3]) || (0xc0..=0xdf).contains(&tail[i + 3]))
            && let Some(pts) = parse_pes_pts(&tail[i + 6..])
        {
            last = Some(pts);
        }
    }
    let ticks = last?.checked_sub(first)?;
    (ticks > 0)
        .then(|| Duration::try_from_secs_f64(ticks as f64 / 90_000.0).ok())
        .flatten()
}

fn next_start_code(file: &mut impl Read) -> Option<u8> {
    let mut zeros = 0u32;
    let mut byte = [0u8; 1];
    let mut scanned = 0usize;
    loop {
        if scanned >= MAX_START_SCAN || file.read_exact(&mut byte).is_err() {
            return None;
        }
        scanned += 1;
        match byte[0] {
            0 => zeros += 1,
            1 if zeros >= 2 => {
                file.read_exact(&mut byte).ok()?;
                return Some(byte[0]);
            }
            _ => zeros = 0,
        }
    }
}

fn skip_pack_header(file: &mut (impl Read + Seek)) -> Option<()> {
    let mut b0 = [0u8; 1];
    file.read_exact(&mut b0).ok()?;
    if (b0[0] & 0xc0) == 0x40 {
        // MPEG-2 pack header: 9 more fixed bytes + 3-bit stuffing length.
        let mut rest = [0u8; 9];
        file.read_exact(&mut rest).ok()?;
        let stuff = i64::from(rest[8] & 0x07);
        if stuff > 0 {
            file.seek(SeekFrom::Current(stuff)).ok()?;
        }
    } else {
        // MPEG-1 pack header: 8 bytes total (7 remaining).
        file.seek(SeekFrom::Current(7)).ok()?;
    }
    Some(())
}

fn skip_sized_pes(file: &mut (impl Read + Seek)) -> Option<()> {
    let mut len_b = [0u8; 2];
    file.read_exact(&mut len_b).ok()?;
    let len = i64::from(u16::from_be_bytes(len_b));
    file.seek(SeekFrom::Current(len)).ok()?;
    Some(())
}

fn read_pes_payload(file: &mut impl Read) -> Option<(Option<u64>, Vec<u8>)> {
    let mut len_b = [0u8; 2];
    file.read_exact(&mut len_b).ok()?;
    let len = usize::from(u16::from_be_bytes(len_b));
    if len == 0 || len > 4 * 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; len];
    file.read_exact(&mut body).ok()?;
    let pts = parse_pes_pts(&body);
    let hdr = pes_header_len(&body)?;
    Some((pts, body[hdr..].to_vec()))
}

fn pes_header_len(body: &[u8]) -> Option<usize> {
    if body.is_empty() {
        return None;
    }
    if (body[0] & 0xc0) == 0x80 {
        // MPEG-2 PES header: 3 fixed bytes + header_data_length.
        let hlen = 3 + usize::from(*body.get(2)?);
        (hlen <= body.len()).then_some(hlen)
    } else {
        // MPEG-1 PES header: skip 0xFF stuffing, optional STD (01xxxxxx), PTS/DTS.
        let mut i = 0usize;
        while body.get(i) == Some(&0xff) && i < 16 {
            i += 1;
        }
        if body.get(i).is_some_and(|b| (b & 0xc0) == 0x40) {
            i += 2;
        }
        let b = *body.get(i)?;
        let hlen = if (b & 0xf0) == 0x20 {
            i + 5
        } else if (b & 0xf0) == 0x30 {
            i + 10
        } else {
            i + 1
        };
        (hlen <= body.len()).then_some(hlen)
    }
}

fn parse_pes_pts(body: &[u8]) -> Option<u64> {
    if body.len() >= 8 && (body[0] & 0xc0) == 0x80 {
        if (body[1] & 0x80) != 0 && usize::from(body[2]) >= 5 {
            return decode_33bit_pts(&body[3..8]);
        }
        return None;
    }
    let mut i = 0usize;
    while body.get(i) == Some(&0xff) && i < 16 {
        i += 1;
    }
    if body.get(i).is_some_and(|b| (b & 0xc0) == 0x40) {
        i += 2;
    }
    let b = *body.get(i)?;
    if (b & 0xe0) == 0x20 && body.len() >= i + 5 {
        decode_33bit_pts(&body[i..i + 5])
    } else {
        None
    }
}

fn decode_33bit_pts(b: &[u8]) -> Option<u64> {
    if (b[0] & 1) == 0 || (b[2] & 1) == 0 || (b[4] & 1) == 0 {
        return None;
    }
    let p = ((u64::from(b[0] >> 1) & 0x07) << 30)
        | (u64::from(b[1]) << 22)
        | ((u64::from(b[2] >> 1) & 0x7f) << 15)
        | (u64::from(b[3]) << 7)
        | (u64::from(b[4] >> 1) & 0x7f);
    Some(p)
}
