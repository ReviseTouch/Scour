//! Unified container demuxer covering Symphonia (`MP4`/`MOV`/`M4A`, `MKV`/
//! `WebM`, `OGG`/`Opus`, `WAV`/`AIFF`/`CAF`, bare `MP3`/`FLAC`/`AAC`), AVI /
//! DivX (`avi`), MPEG-1 Program/Elementary Streams (`ps`), and IVF (`DKIF`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use symphonia::core::codecs::video::well_known::*;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use super::adec::AudioDec;
use super::avi::{self, AviDemux};
use super::ps::PsDemux;
use super::vdec::VideoCodec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PacketKind {
    Video,
    Audio,
}

pub(super) struct RawPacket {
    pub(super) kind: PacketKind,
    pub(super) pts: Duration,
    pub(super) data: Vec<u8>,
}

pub(super) struct VideoTrack {
    pub(super) codec: VideoCodec,
    pub(super) extra: Vec<u8>,
    pub(super) size: Option<(u32, u32)>,
    pub(super) fps: f64,
}

enum Source {
    Sym(SymDemux),
    Avi(Box<AviDemux>),
    Ps(PsDemux),
    Ivf(IvfDemux),
}

pub(super) struct Demuxer {
    src: Source,
    pub(super) video: Option<VideoTrack>,
    pub(super) audio: Option<AudioDec>,
    pub(super) duration: Option<Duration>,
}

impl Demuxer {
    pub(super) fn open(path: &Path) -> Option<Self> {
        let mut head = [0u8; 16];
        let mut f = File::open(path).ok()?;
        let n = f.read(&mut head).ok()?;
        let _ = f.seek(SeekFrom::Start(0));

        if n >= 12
            && &head[0..4] == b"RIFF"
            && (&head[8..12] == b"AVI " || &head[8..12] == b"AVIX")
            && let Some(mut avi) = AviDemux::open(f)
        {
            let video = avi.video.take();
            let audio = avi.audio.take();
            let duration = avi.duration;
            return Some(Self {
                src: Source::Avi(Box::new(avi)),
                video,
                audio,
                duration,
            });
        }

        if n >= 4
            && &head[0..4] == b"DKIF"
            && let Ok(f) = File::open(path)
            && let Some(mut ivf) = IvfDemux::open(f)
        {
            let video = ivf.video.take();
            let duration = ivf.duration;
            return Some(Self {
                src: Source::Ivf(ivf),
                video,
                audio: None,
                duration,
            });
        }

        if n >= 4
            && (head[0..4] == [0, 0, 1, 0xba] || head[0..4] == [0, 0, 1, 0xb3])
            && let Ok(f) = File::open(path)
            && let Some(mut ps) = PsDemux::open(f)
        {
            let video = ps.video.take();
            let audio = ps.audio.take();
            let duration = ps.duration;
            return Some(Self {
                src: Source::Ps(ps),
                video,
                audio,
                duration,
            });
        }

        let mut sym = SymDemux::open(path)?;
        let video = sym.video.take();
        let audio = sym.audio.take();
        let duration = sym.duration;
        Some(Self {
            src: Source::Sym(sym),
            video,
            audio,
            duration,
        })
    }

    pub(super) fn next_packet(&mut self) -> Option<RawPacket> {
        match &mut self.src {
            Source::Sym(s) => s.next_packet(),
            Source::Avi(a) => a.next_packet(),
            Source::Ps(p) => p.next_packet(),
            Source::Ivf(i) => i.next_packet(),
        }
    }

    pub(super) fn seek(&mut self, to: Duration) -> Duration {
        match &mut self.src {
            Source::Sym(s) => s.seek(to),
            Source::Avi(a) => a.seek(to),
            Source::Ps(p) => p.seek(to),
            Source::Ivf(i) => i.seek(to),
        }
    }
}

struct SymDemux {
    reader: Box<dyn FormatReader>,
    v_track: Option<(u32, Option<TimeBase>, Timestamp)>,
    a_track: Option<(u32, Option<TimeBase>, Timestamp)>,
    video: Option<VideoTrack>,
    audio: Option<AudioDec>,
    duration: Option<Duration>,
}

impl SymDemux {
    fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let reader = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .ok()?;

        let mut v_track = None;
        let mut video = None;
        let mut duration: Option<Duration> = None;

        if let Some(t) = reader.default_track(TrackType::Video)
            && let Some(vp) = t.codec_params.as_ref().and_then(|p| p.video())
            && let Some(codec) = map_sym_video(vp.codec)
        {
            let extra = vp
                .extra_data
                .first()
                .map(|e| e.data.to_vec())
                .unwrap_or_default();
            let size = vp
                .width
                .zip(vp.height)
                .map(|(w, h)| (u32::from(w), u32::from(h)));
            let tdur = track_duration(t);
            let fps = match (t.num_frames, tdur) {
                (Some(n), Some(d)) if n > 1 && d.as_secs_f64() > 0.0 => {
                    (n as f64 / d.as_secs_f64()).clamp(1.0, 120.0)
                }
                _ => 25.0,
            };
            if let Some(d) = tdur {
                duration = Some(duration.map_or(d, |cur| cur.max(d)));
            }
            v_track = Some((t.id, t.time_base, t.start_ts));
            video = Some(VideoTrack {
                codec,
                extra,
                size,
                fps,
            });
        }

        let mut a_track = None;
        let mut audio = None;
        if let Some(t) = reader.default_track(TrackType::Audio)
            && let Some(ap) = t.codec_params.as_ref().and_then(|p| p.audio())
            && let Some(dec) = AudioDec::from_params(ap)
        {
            if let Some(d) = track_duration(t) {
                duration = Some(duration.map_or(d, |cur| cur.max(d)));
            }
            a_track = Some((t.id, t.time_base, t.start_ts));
            audio = Some(dec);
        }

        if video.is_none() && audio.is_none() {
            return None;
        }
        Some(Self {
            reader,
            v_track,
            a_track,
            video,
            audio,
            duration,
        })
    }

    fn next_packet(&mut self) -> Option<RawPacket> {
        loop {
            let pkt = self.reader.next_packet().ok()??;
            if let Some((id, tb, start_ts)) = self.v_track
                && pkt.track_id == id
            {
                return Some(RawPacket {
                    kind: PacketKind::Video,
                    pts: calc_pts(pkt.pts, start_ts, tb),
                    data: pkt.data.into_vec(),
                });
            }
            if let Some((id, tb, start_ts)) = self.a_track
                && pkt.track_id == id
            {
                return Some(RawPacket {
                    kind: PacketKind::Audio,
                    pts: calc_pts(pkt.pts, start_ts, tb),
                    data: pkt.data.into_vec(),
                });
            }
        }
    }

    fn seek(&mut self, to: Duration) -> Duration {
        let track_id = self
            .v_track
            .map(|t| t.0)
            .or_else(|| self.a_track.map(|t| t.0));
        let Some(time) = Time::try_from_secs_f64(to.as_secs_f64()) else {
            return to;
        };
        if let Ok(seeked) = self
            .reader
            .seek(SeekMode::Coarse, SeekTo::Time { time, track_id })
        {
            let tb = self
                .v_track
                .filter(|t| t.0 == seeked.track_id)
                .and_then(|t| t.1)
                .or_else(|| {
                    self.a_track
                        .filter(|t| t.0 == seeked.track_id)
                        .and_then(|t| t.1)
                });
            if let Some(tb) = tb
                && let Some(t) = tb.calc_time(seeked.actual_ts)
            {
                return Duration::try_from_secs_f64(t.as_secs_f64().max(0.0))
                    .unwrap_or(Duration::ZERO);
            }
        }
        to
    }
}

fn map_sym_video(id: symphonia::core::codecs::video::VideoCodecId) -> Option<VideoCodec> {
    Some(match id {
        CODEC_ID_H264 => VideoCodec::H264,
        CODEC_ID_HEVC => VideoCodec::Hevc,
        CODEC_ID_AV1 => VideoCodec::Av1,
        CODEC_ID_MPEG4 => VideoCodec::Mpeg4,
        CODEC_ID_VP8 => VideoCodec::Vp8,
        CODEC_ID_MPEG1 => VideoCodec::Mpeg1,
        CODEC_ID_MJPEG => VideoCodec::Mjpeg,
        _ => return None,
    })
}

fn track_duration(t: &symphonia::core::formats::Track) -> Option<Duration> {
    let tb = t.time_base?;
    let dur = t.duration?;
    let secs = tb.calc_duration(dur)?.as_secs_f64();
    (secs > 0.0)
        .then(|| Duration::try_from_secs_f64(secs).ok())
        .flatten()
}

fn calc_pts(pts: Timestamp, start_ts: Timestamp, tb: Option<TimeBase>) -> Duration {
    let Some(tb) = tb else {
        return Duration::ZERO;
    };
    let Some(t) = tb.calc_time(pts) else {
        return Duration::ZERO;
    };
    let base = tb.calc_time(start_ts).map_or(0.0, |b| b.as_secs_f64());
    Duration::try_from_secs_f64((t.as_secs_f64() - base).max(0.0)).unwrap_or(Duration::ZERO)
}

struct IvfDemux {
    file: File,
    tb_num: u32,
    tb_den: u32,
    video: Option<VideoTrack>,
    duration: Option<Duration>,
}

impl IvfDemux {
    fn open(mut file: File) -> Option<Self> {
        let mut hdr = [0u8; 32];
        file.read_exact(&mut hdr).ok()?;
        if &hdr[0..4] != b"DKIF" {
            return None;
        }
        let codec = avi::map_fourcc([hdr[8], hdr[9], hdr[10], hdr[11]])?;
        let w = u32::from(u16::from_le_bytes([hdr[12], hdr[13]]));
        let h = u32::from(u16::from_le_bytes([hdr[14], hdr[15]]));
        let tb_den = u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]).max(1);
        let tb_num = u32::from_le_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]).max(1);
        let frames = u64::from(u32::from_le_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]));
        let fps = (f64::from(tb_den) / f64::from(tb_num)).clamp(1.0, 120.0);
        let duration = (frames > 0)
            .then(|| {
                Duration::try_from_secs_f64(frames as f64 * f64::from(tb_num) / f64::from(tb_den))
                    .ok()
            })
            .flatten();
        Some(Self {
            file,
            tb_num,
            tb_den,
            video: Some(VideoTrack {
                codec,
                extra: Vec::new(),
                size: (w > 0 && h > 0).then_some((w, h)),
                fps,
            }),
            duration,
        })
    }

    fn next_packet(&mut self) -> Option<RawPacket> {
        let mut hdr = [0u8; 12];
        self.file.read_exact(&mut hdr).ok()?;
        let sz = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        if sz == 0 || sz > 16 << 20 {
            return None;
        }
        let ts = u64::from_le_bytes([
            hdr[4], hdr[5], hdr[6], hdr[7], hdr[8], hdr[9], hdr[10], hdr[11],
        ]);
        let mut data = vec![0u8; sz];
        self.file.read_exact(&mut data).ok()?;
        let pts = Duration::try_from_secs_f64(
            ts as f64 * f64::from(self.tb_num) / f64::from(self.tb_den),
        )
        .unwrap_or(Duration::ZERO);
        Some(RawPacket {
            kind: PacketKind::Video,
            pts,
            data,
        })
    }

    fn seek(&mut self, _to: Duration) -> Duration {
        let _ = self.file.seek(SeekFrom::Start(32));
        Duration::ZERO
    }
}
