//! Pure-Rust AVI / DivX RIFF container demuxer (`RIFF....AVI `).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;

use super::adec::AudioDec;
use super::demux::{PacketKind, RawPacket, VideoTrack};
use super::vdec::VideoCodec;

const MAX_PACKET: usize = 16 << 20;
const MAX_IDX_ENTRIES: usize = 500_000;

struct AviIndex {
    stream: u8,
    keyframe: bool,
    offset: u64,
    pts: Duration,
}

pub(super) struct AviDemux {
    file: File,
    file_len: u64,
    movi_data: u64,
    movi_end: u64,
    video_idx: Option<u8>,
    audio_idx: Option<u8>,
    pub(super) video: Option<VideoTrack>,
    pub(super) audio: Option<AudioDec>,
    pub(super) duration: Option<Duration>,
    frame_num: u64,
    fps_num: u32,
    fps_den: u32,
    audio_bytes: u64,
    audio_bps: u32,
    audio_block: u32,
    audio_scale: u32,
    audio_rate: u32,
    index: Vec<AviIndex>,
}

impl AviDemux {
    pub(super) fn open(mut file: File) -> Option<Self> {
        let file_len = file.metadata().ok()?.len();
        let mut head = [0u8; 12];
        file.read_exact(&mut head).ok()?;
        if &head[0..4] != b"RIFF" || (&head[8..12] != b"AVI " && &head[8..12] != b"AVIX") {
            return None;
        }
        let mut video_idx = None;
        let mut audio_idx = None;
        let mut video = None;
        let mut audio = None;
        let (mut fps_num, mut fps_den) = (25u32, 1u32);
        let mut total_frames = 0u64;
        let (mut audio_bps, mut audio_block, mut audio_scale, mut audio_rate) = (0u32, 0u32, 0u32, 0u32);
        let (mut movi_data, mut movi_end) = (0u64, file_len);
        let mut idx1_pos = None;
        let mut stream_no = 0u8;

        while let Some((tag, size, start)) = next_chunk(&mut file, file_len) {
            let next = padded_end(start, size, file_len);
            if &tag == b"LIST" && size >= 4 {
                let mut kind = [0u8; 4];
                if file.read_exact(&mut kind).is_ok() {
                    if &kind == b"hdrl" {
                        parse_hdrl(
                            &mut file,
                            next,
                            &mut stream_no,
                            &mut video_idx,
                            &mut video,
                            &mut fps_num,
                            &mut fps_den,
                            &mut total_frames,
                            &mut audio_idx,
                            &mut audio,
                            &mut audio_bps,
                            &mut audio_block,
                            &mut audio_scale,
                            &mut audio_rate,
                        );
                    } else if &kind == b"movi" && movi_data == 0 {
                        movi_data = start + 4;
                        movi_end = next;
                    }
                }
            } else if &tag == b"idx1" && idx1_pos.is_none() {
                idx1_pos = Some((start, size));
            }
            if file.seek(SeekFrom::Start(next)).is_err() {
                break;
            }
        }
        if movi_data == 0 || (video.is_none() && audio.is_none()) {
            return None;
        }
        let duration = (total_frames > 0 && fps_num > 0).then(|| {
            Duration::from_secs_f64(total_frames as f64 * f64::from(fps_den) / f64::from(fps_num))
        });
        let index = idx1_pos
            .map(|(pos, sz)| {
                read_idx1(
                    &mut file,
                    pos,
                    sz,
                    movi_data,
                    file_len,
                    video_idx,
                    audio_idx,
                    fps_num,
                    fps_den,
                    audio_bps,
                )
            })
            .unwrap_or_default();
        file.seek(SeekFrom::Start(movi_data)).ok()?;
        Some(Self {
            file,
            file_len,
            movi_data,
            movi_end,
            video_idx,
            audio_idx,
            video,
            audio,
            duration,
            frame_num: 0,
            fps_num: fps_num.max(1),
            fps_den: fps_den.max(1),
            audio_bytes: 0,
            audio_bps,
            audio_block,
            audio_scale,
            audio_rate,
            index,
        })
    }

    pub(super) fn next_packet(&mut self) -> Option<RawPacket> {
        loop {
            let pos = self.file.stream_position().ok()?;
            if pos >= self.movi_end {
                return None;
            }
            let (tag, size, start) = next_chunk(&mut self.file, self.movi_end)?;
            let next = padded_end(start, size, self.movi_end);
            if &tag == b"LIST" && size >= 4 {
                let mut kind = [0u8; 4];
                let _ = self.file.read_exact(&mut kind);
                continue;
            }
            if let Some(stream) = stream_of_tag(&tag) {
                if Some(stream) == self.video_idx && size <= MAX_PACKET as u64 {
                    let mut data = vec![0u8; size as usize];
                    self.file.read_exact(&mut data).ok()?;
                    let _ = self.file.seek(SeekFrom::Start(next));
                    let pts = Duration::from_secs_f64(
                        self.frame_num as f64 * f64::from(self.fps_den) / f64::from(self.fps_num),
                    );
                    self.frame_num += 1;
                    if data.is_empty() {
                        continue;
                    }
                    return Some(RawPacket {
                        kind: PacketKind::Video,
                        pts,
                        data,
                    });
                } else if Some(stream) == self.audio_idx && size <= MAX_PACKET as u64 {
                    let mut data = vec![0u8; size as usize];
                    self.file.read_exact(&mut data).ok()?;
                    let _ = self.file.seek(SeekFrom::Start(next));
                    let pts = self.audio_pts();
                    self.audio_bytes += size;
                    return Some(RawPacket {
                        kind: PacketKind::Audio,
                        pts,
                        data,
                    });
                }
            }
            self.file.seek(SeekFrom::Start(next)).ok()?;
        }
    }

    pub(super) fn seek(&mut self, to: Duration) -> Duration {
        if let Some(v_id) = self.video_idx
            && !self.index.is_empty()
        {
            let mut best = None;
            let mut v_count = 0u64;
            for entry in &self.index {
                if entry.stream == v_id {
                    if entry.keyframe && (entry.pts <= to || best.is_none()) {
                        best = Some((entry.offset, entry.pts, v_count));
                    }
                    if entry.pts > to && best.is_some() {
                        break;
                    }
                    v_count += 1;
                }
            }
            if let Some((offset, pts, frame_no)) = best
                && offset < self.file_len
                && self.file.seek(SeekFrom::Start(offset)).is_ok()
            {
                self.frame_num = frame_no;
                if self.audio_bps > 0 {
                    self.audio_bytes = (pts.as_secs_f64() * f64::from(self.audio_bps)) as u64;
                }
                return pts;
            }
        }
        let _ = self.file.seek(SeekFrom::Start(self.movi_data));
        self.frame_num = 0;
        self.audio_bytes = 0;
        Duration::ZERO
    }

    fn audio_pts(&self) -> Duration {
        if self.audio_bps > 0 {
            Duration::from_secs_f64(self.audio_bytes as f64 / f64::from(self.audio_bps))
        } else if self.audio_block > 0 && self.audio_rate > 0 && self.audio_scale > 0 {
            let blocks = self.audio_bytes / u64::from(self.audio_block);
            Duration::from_secs_f64(
                blocks as f64 * f64::from(self.audio_scale) / f64::from(self.audio_rate),
            )
        } else {
            Duration::ZERO
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_hdrl(
    file: &mut File,
    end: u64,
    stream_no: &mut u8,
    video_idx: &mut Option<u8>,
    video: &mut Option<VideoTrack>,
    fps_num: &mut u32,
    fps_den: &mut u32,
    total_frames: &mut u64,
    audio_idx: &mut Option<u8>,
    audio: &mut Option<AudioDec>,
    audio_bps: &mut u32,
    audio_block: &mut u32,
    audio_scale: &mut u32,
    audio_rate: &mut u32,
) {
    while let Some((tag, size, start)) = next_chunk(file, end) {
        let next = padded_end(start, size, end);
        if &tag == b"LIST" && size >= 4 {
            let mut kind = [0u8; 4];
            if file.read_exact(&mut kind).is_ok() && &kind == b"strl" {
                let idx = *stream_no;
                *stream_no = stream_no.saturating_add(1);
                parse_strl(
                    file,
                    next,
                    idx,
                    video_idx,
                    video,
                    fps_num,
                    fps_den,
                    total_frames,
                    audio_idx,
                    audio,
                    audio_bps,
                    audio_block,
                    audio_scale,
                    audio_rate,
                );
            }
        }
        if file.seek(SeekFrom::Start(next)).is_err() {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_strl(
    file: &mut File,
    end: u64,
    idx: u8,
    video_idx: &mut Option<u8>,
    video: &mut Option<VideoTrack>,
    fps_num: &mut u32,
    fps_den: &mut u32,
    total_frames: &mut u64,
    audio_idx: &mut Option<u8>,
    audio: &mut Option<AudioDec>,
    audio_bps: &mut u32,
    audio_block: &mut u32,
    audio_scale: &mut u32,
    audio_rate: &mut u32,
) {
    let mut fcc_type = [0u8; 4];
    let mut fcc_handler = [0u8; 4];
    let (mut scale, mut rate, mut length) = (1u32, 25u32, 0u32);
    let mut strf = Vec::new();
    while let Some((tag, size, start)) = next_chunk(file, end) {
        let next = padded_end(start, size, end);
        if &tag == b"strh" && size >= 36 {
            let mut b = vec![0u8; size.min(64) as usize];
            if file.read_exact(&mut b).is_ok() {
                fcc_type.copy_from_slice(&b[0..4]);
                fcc_handler.copy_from_slice(&b[4..8]);
                scale = u32::from_le_bytes([b[20], b[21], b[22], b[23]]);
                rate = u32::from_le_bytes([b[24], b[25], b[26], b[27]]);
                length = u32::from_le_bytes([b[32], b[33], b[34], b[35]]);
            }
        } else if &tag == b"strf" && size <= 65_536 {
            strf.resize(size as usize, 0);
            let _ = file.read_exact(&mut strf);
        }
        if file.seek(SeekFrom::Start(next)).is_err() {
            break;
        }
    }
    if &fcc_type == b"vids" && video.is_none() && strf.len() >= 40 {
        let width = u32::from_le_bytes([strf[4], strf[5], strf[6], strf[7]]);
        let height = i32::from_le_bytes([strf[8], strf[9], strf[10], strf[11]]).unsigned_abs();
        let compression = [strf[16], strf[17], strf[18], strf[19]];
        if let Some(codec) = map_fourcc(compression).or_else(|| map_fourcc(fcc_handler)) {
            let extra = if strf.len() > 40 {
                strf[40..].to_vec()
            } else {
                Vec::new()
            };
            if rate > 0 && scale > 0 {
                *fps_num = rate;
                *fps_den = scale;
            }
            *total_frames = u64::from(length);
            *video_idx = Some(idx);
            *video = Some(VideoTrack {
                codec,
                extra,
                size: (width > 0 && height > 0).then_some((width, height)),
                fps: f64::from(*fps_num) / f64::from((*fps_den).max(1)),
            });
        }
    } else if &fcc_type == b"auds" && audio.is_none() && strf.len() >= 16 {
        let tag = u16::from_le_bytes([strf[0], strf[1]]);
        let ch = u16::from_le_bytes([strf[2], strf[3]]);
        let srate = u32::from_le_bytes([strf[4], strf[5], strf[6], strf[7]]);
        let avg_bps = u32::from_le_bytes([strf[8], strf[9], strf[10], strf[11]]);
        let align = u16::from_le_bytes([strf[12], strf[13]]);
        let bits = u16::from_le_bytes([strf[14], strf[15]]);
        let extra = if strf.len() > 18 {
            let cb = usize::from(u16::from_le_bytes([strf[16], strf[17]]));
            strf.get(18..18 + cb).unwrap_or(&strf[18..])
        } else {
            &[]
        };
        if let Some(dec) = AudioDec::from_wave_tag(tag, ch, srate, bits, align, extra) {
            *audio_idx = Some(idx);
            *audio = Some(dec);
            *audio_bps = avg_bps;
            *audio_block = u32::from(align);
            *audio_scale = scale;
            *audio_rate = rate;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_idx1(
    file: &mut File,
    pos: u64,
    size: u64,
    movi_data: u64,
    file_len: u64,
    video_idx: Option<u8>,
    audio_idx: Option<u8>,
    fps_num: u32,
    fps_den: u32,
    audio_bps: u32,
) -> Vec<AviIndex> {
    if file.seek(SeekFrom::Start(pos)).is_err() {
        return Vec::new();
    }
    let count = ((size / 16) as usize).min(MAX_IDX_ENTRIES);
    let mut raw = vec![0u8; count * 16];
    if file.read_exact(&mut raw).is_err() {
        return Vec::new();
    }
    let base_from_movi = raw.get(8..12).is_some_and(|b| {
        let first_off = u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        first_off < movi_data
    });
    let base = if base_from_movi { movi_data - 4 } else { 0 };
    let mut out = Vec::new();
    let mut v_no = 0u64;
    let mut a_bytes = 0u64;
    for item in raw.as_chunks::<16>().0 {
        let tag = [item[0], item[1], item[2], item[3]];
        let Some(stream) = stream_of_tag(&tag) else {
            continue;
        };
        let flags = u32::from_le_bytes([item[4], item[5], item[6], item[7]]);
        let rel = u64::from(u32::from_le_bytes([item[8], item[9], item[10], item[11]]));
        let len = u64::from(u32::from_le_bytes([item[12], item[13], item[14], item[15]]));
        let offset = base + rel;
        if offset >= file_len {
            continue;
        }
        if Some(stream) == video_idx {
            let pts = Duration::from_secs_f64(
                v_no as f64 * f64::from(fps_den.max(1)) / f64::from(fps_num.max(1)),
            );
            v_no += 1;
            out.push(AviIndex {
                stream,
                keyframe: (flags & 0x10) != 0,
                offset,
                pts,
            });
        } else if Some(stream) == audio_idx && audio_bps > 0 {
            a_bytes += len;
            let _ = a_bytes;
        }
    }
    out
}

pub(super) fn map_fourcc(cc: [u8; 4]) -> Option<VideoCodec> {
    let up = cc.map(|b| b.to_ascii_uppercase());
    Some(match &up {
        b"H264" | b"AVC1" | b"X264" | b"DAVC" | b"VSSH" => VideoCodec::H264,
        b"HEVC" | b"H265" | b"HVC1" | b"HEV1" | b"X265" => VideoCodec::Hevc,
        b"AV01" => VideoCodec::Av1,
        b"FMP4" | b"MP4V" | b"XVID" | b"DIVX" | b"DX50" | b"DIV4" | b"MP4S" | b"M4S2"
        | b"3IV2" | b"BLZ0" | b"RMP4" => VideoCodec::Mpeg4,
        b"VP80" => VideoCodec::Vp8,
        b"MPG1" | b"MPEG" | b"PIM1" => VideoCodec::Mpeg1,
        b"MJPG" | b"JPEG" | b"DMB1" | b"LJPG" => VideoCodec::Mjpeg,
        _ => return None,
    })
}

fn stream_of_tag(tag: &[u8; 4]) -> Option<u8> {
    if !tag[0].is_ascii_digit() || !tag[1].is_ascii_digit() {
        return None;
    }
    let kind = [tag[2].to_ascii_lowercase(), tag[3].to_ascii_lowercase()];
    if !matches!(&kind, b"dc" | b"db" | b"wb") {
        return None;
    }
    Some((tag[0] - b'0') * 10 + (tag[1] - b'0'))
}

fn next_chunk(file: &mut File, limit: u64) -> Option<([u8; 4], u64, u64)> {
    let pos = file.stream_position().ok()?;
    if pos + 8 > limit {
        return None;
    }
    let mut head = [0u8; 8];
    file.read_exact(&mut head).ok()?;
    let tag = [head[0], head[1], head[2], head[3]];
    let size = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
    Some((tag, size, pos + 8))
}

fn padded_end(start: u64, size: u64, limit: u64) -> u64 {
    start.saturating_add(size).saturating_add(size & 1).min(limit)
}
