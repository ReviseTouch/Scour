//! Pure-Rust media playback, first-frame extraction, and waveform fallback.
//! Invoked automatically when the OS media engine is absent or lacks a codec.

mod adec;
mod audio_out;
mod avi;
mod demux;
mod ps;
mod vdec;
mod yuv;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use crate::{Command, Desired, Frame, Link};
use audio_out::Sink;
use demux::{Demuxer, PacketKind};
use vdec::VideoDec;

const FIRST_FRAME_BUDGET: usize = 96;
const WAVE_DEADLINE: Duration = Duration::from_secs(4);
const IDLE_WAIT: Duration = Duration::from_millis(20);

/// Extract the first displayable video frame of `path` scaled within `side`,
/// using only pure-Rust demuxers and codecs.
pub fn first_frame(path: &Path, side: u32) -> Option<Frame> {
    let side = side.clamp(16, 4096);
    let mut dmx = Demuxer::open(path)?;
    let vt = dmx.video.take()?;
    let mut vdec = VideoDec::new(vt.codec, &vt.extra, vt.size);
    let mut seen = 0usize;
    while seen < FIRST_FRAME_BUDGET {
        let Some(pkt) = dmx.next_packet() else {
            break;
        };
        if pkt.kind != PacketKind::Video {
            continue;
        }
        seen += 1;
        if let Some(frame) = vdec.decode(&pkt.data, (side, side)).into_iter().next() {
            return Some(frame);
        }
    }
    None
}

/// Whether the pure-Rust fallback recognizes a decodable video stream in `path`.
/// Asked only where GStreamer is the player: the others have their own.
#[cfg(all(unix, not(target_vendor = "apple")))]
pub(crate) fn can_decode_video(path: &Path) -> bool {
    Demuxer::open(path).is_some_and(|d| d.video.is_some())
}

/// Pure-Rust audio waveform fallback (`buckets` values in `0..=1`).
pub(crate) fn waveform(path: &Path, buckets: usize, stop: &AtomicBool) -> Option<Vec<f32>> {
    if buckets == 0 || stop.load(Ordering::Relaxed) {
        return None;
    }
    let mut dmx = Demuxer::open(path)?;
    let mut adec = dmx.audio.take()?;
    let deadline = Instant::now() + WAVE_DEADLINE;
    let mut peaks: Option<crate::wave::Peaks> = None;
    let mut samples = Vec::new();
    while let Some(pkt) = dmx.next_packet() {
        if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return None;
        }
        if pkt.kind != PacketKind::Audio {
            continue;
        }
        if let Some((rate, ch)) = adec.decode_f32(&pkt.data, &mut samples) {
            peaks
                .get_or_insert_with(|| crate::wave::Peaks::new(rate, ch))
                .push(&samples);
        }
    }
    peaks?.finish(buckets)
}

/// Run the pure-Rust software player on the caller's thread. Returns `false`
/// before touching [`Link`] if neither video nor audio in `path` is supported.
pub(crate) fn run(
    path: &Path,
    fit: (u32, u32),
    initial: Desired,
    rx: &Receiver<Command>,
    link: &Link,
) -> bool {
    let Some(mut dmx) = Demuxer::open(path) else {
        return false;
    };
    let mut vdec = dmx
        .video
        .take()
        .map(|vt| (VideoDec::new(vt.codec, &vt.extra, vt.size), vt.fps.max(1.0)));
    let mut adec = dmx.audio.take();
    if vdec.is_none() && adec.is_none() {
        return false;
    }

    let duration = dmx.duration;
    let mut v_queue: VecDeque<(Duration, Frame)> = VecDeque::new();
    let mut a_queue: VecDeque<(Duration, Vec<u8>)> = VecDeque::new();
    let mut eof = false;

    // Prime the first picture (if there is a video track) so `ready` opens with a frame.
    if let Some((vd, fps)) = &mut vdec {
        let mut tries = 0usize;
        while v_queue.is_empty() && tries < FIRST_FRAME_BUDGET {
            match dmx.next_packet() {
                Some(pkt) if pkt.kind == PacketKind::Video => {
                    tries += 1;
                    push_decoded(vd, *fps, pkt.pts, &pkt.data, fit, &mut v_queue);
                }
                Some(pkt) => {
                    if adec.is_some() && a_queue.len() < 256 {
                        a_queue.push_back((pkt.pts, pkt.data));
                    }
                }
                None => {
                    eof = true;
                    break;
                }
            }
        }
        if v_queue.is_empty() && adec.is_none() {
            return false;
        }
    }

    let mut pos = Duration::ZERO;
    if let Some((_, first)) = v_queue.pop_front() {
        link.picture(first.width, first.height, first.rgba);
    }

    let mut playing = initial.playing;
    let mut muted = initial.muted;
    let mut ended = false;
    let mut sink: Option<Sink> = None;
    let mut pcm_buf = Vec::new();
    let mut clock_anchor = Instant::now();
    let mut pos_anchor = Duration::ZERO;

    if let Some(target) = initial.seek {
        pos = perform_seek(
            &mut dmx,
            &mut vdec,
            &mut adec,
            &mut sink,
            &mut v_queue,
            &mut a_queue,
            &mut eof,
            target,
            fit,
            link,
        );
        pos_anchor = pos;
        clock_anchor = Instant::now();
    }

    publish(link, playing, ended, pos, duration);

    loop {
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    if handle_cmd(
                        cmd,
                        &mut dmx,
                        &mut vdec,
                        &mut adec,
                        &mut sink,
                        &mut v_queue,
                        &mut a_queue,
                        &mut eof,
                        &mut playing,
                        &mut muted,
                        &mut ended,
                        &mut pos,
                        &mut pos_anchor,
                        &mut clock_anchor,
                        fit,
                        link,
                    ) {
                        return true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return true,
            }
        }

        if !playing {
            publish(link, false, ended, pos, duration);
            match rx.recv_timeout(IDLE_WAIT) {
                Ok(cmd) => {
                    if handle_cmd(
                        cmd,
                        &mut dmx,
                        &mut vdec,
                        &mut adec,
                        &mut sink,
                        &mut v_queue,
                        &mut a_queue,
                        &mut eof,
                        &mut playing,
                        &mut muted,
                        &mut ended,
                        &mut pos,
                        &mut pos_anchor,
                        &mut clock_anchor,
                        fit,
                        link,
                    ) {
                        return true;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return true,
            }
            continue;
        }

        // Fill small lookahead queues while playing.
        while !eof
            && ((vdec.is_some() && v_queue.len() < 4) || (adec.is_some() && a_queue.len() < 6))
        {
            match dmx.next_packet() {
                Some(pkt) if pkt.kind == PacketKind::Video => {
                    if let Some((vd, fps)) = &mut vdec {
                        push_decoded(vd, *fps, pkt.pts, &pkt.data, fit, &mut v_queue);
                    }
                }
                Some(pkt) => {
                    if adec.is_some() {
                        a_queue.push_back((pkt.pts, pkt.data));
                    }
                }
                None => {
                    eof = true;
                    break;
                }
            }
        }

        let now_pos = pos_anchor + clock_anchor.elapsed();
        pos = duration.map_or(now_pos, |d| now_pos.min(d));

        // Feed due audio packets.
        if let Some(ad) = &mut adec {
            while a_queue
                .front()
                .is_some_and(|(pts, _)| *pts <= now_pos + Duration::from_millis(80))
            {
                let (pts, data) = a_queue.pop_front().unwrap();
                if pts > pos {
                    pos = duration.map_or(pts, |d| pts.min(d));
                }
                if let Some((rate, ch)) = ad.decode_i16(&data, &mut pcm_buf)
                    && !muted
                {
                    if !sink.as_ref().is_some_and(|s| s.matches(rate, ch)) {
                        sink = Sink::open(rate, ch);
                    }
                    if let Some(s) = &mut sink {
                        s.write(&pcm_buf);
                    }
                }
            }
        }

        // Present due video frame(s), dropping stale ones if CPU lags behind wall clock.
        let mut shown = None;
        while v_queue.front().is_some_and(|(pts, _)| *pts <= now_pos) {
            shown = v_queue.pop_front();
        }
        if let Some((pts, frame)) = shown {
            if adec.is_none() && pts > pos {
                pos = duration.map_or(pts, |d| pts.min(d));
            }
            link.picture(frame.width, frame.height, frame.rgba);
        }

        if eof && v_queue.is_empty() && a_queue.is_empty() {
            playing = false;
            ended = true;
            if let Some(d) = duration {
                pos = d;
            }
            publish(link, false, true, pos, duration);
            continue;
        }

        publish(link, true, false, pos, duration);

        let sleep_for = if let Some((next_pts, _)) = v_queue.front() {
            next_pts
                .saturating_sub(pos_anchor + clock_anchor.elapsed())
                .min(IDLE_WAIT)
        } else {
            Duration::from_millis(8)
        };
        if !sleep_for.is_zero() {
            std::thread::sleep(sleep_for);
        }
    }
}

fn push_decoded(
    vd: &mut VideoDec,
    fps: f64,
    pts: Duration,
    data: &[u8],
    fit: (u32, u32),
    queue: &mut VecDeque<(Duration, Frame)>,
) {
    let step = Duration::from_secs_f64(1.0 / fps.max(1.0));
    for (i, f) in vd.decode(data, fit).into_iter().enumerate() {
        queue.push_back((pts + step.mul_f64(i as f64), f));
    }
}

#[allow(clippy::too_many_arguments)]
fn perform_seek(
    dmx: &mut Demuxer,
    vdec: &mut Option<(VideoDec, f64)>,
    adec: &mut Option<adec::AudioDec>,
    sink: &mut Option<Sink>,
    v_queue: &mut VecDeque<(Duration, Frame)>,
    a_queue: &mut VecDeque<(Duration, Vec<u8>)>,
    eof: &mut bool,
    to: Duration,
    fit: (u32, u32),
    link: &Link,
) -> Duration {
    v_queue.clear();
    a_queue.clear();
    *eof = false;
    if let Some(s) = sink {
        s.flush();
    }
    if let Some((vd, _)) = vdec {
        vd.reset();
    }
    if let Some(ad) = adec {
        ad.reset();
    }
    let landed = dmx.seek(to);
    if let Some((vd, _)) = vdec {
        let mut tries = 0usize;
        let mut best: Option<(Duration, Frame)> = None;
        while tries < FIRST_FRAME_BUDGET {
            match dmx.next_packet() {
                Some(pkt) if pkt.kind == PacketKind::Video => {
                    tries += 1;
                    for f in vd.decode(&pkt.data, fit) {
                        let reached = pkt.pts >= to || tries >= 24;
                        best = Some((pkt.pts, f));
                        if reached {
                            break;
                        }
                    }
                    if best.as_ref().is_some_and(|(p, _)| *p >= to) || tries >= 24 {
                        break;
                    }
                }
                Some(pkt) => {
                    if adec.is_some() && pkt.pts >= landed && a_queue.len() < 128 {
                        a_queue.push_back((pkt.pts, pkt.data));
                    }
                }
                None => {
                    *eof = true;
                    break;
                }
            }
        }
        if let Some((pts, f)) = best {
            link.picture(f.width, f.height, f.rgba);
            return pts.max(landed);
        }
    }
    landed
}

#[allow(clippy::too_many_arguments)]
fn handle_cmd(
    cmd: Command,
    dmx: &mut Demuxer,
    vdec: &mut Option<(VideoDec, f64)>,
    adec: &mut Option<adec::AudioDec>,
    sink: &mut Option<Sink>,
    v_queue: &mut VecDeque<(Duration, Frame)>,
    a_queue: &mut VecDeque<(Duration, Vec<u8>)>,
    eof: &mut bool,
    playing: &mut bool,
    muted: &mut bool,
    ended: &mut bool,
    pos: &mut Duration,
    pos_anchor: &mut Duration,
    clock_anchor: &mut Instant,
    fit: (u32, u32),
    link: &Link,
) -> bool {
    match cmd {
        Command::Quit => return true,
        Command::Play => {
            if *ended {
                *pos = perform_seek(
                    dmx,
                    vdec,
                    adec,
                    sink,
                    v_queue,
                    a_queue,
                    eof,
                    Duration::ZERO,
                    fit,
                    link,
                );
                *ended = false;
            }
            *pos_anchor = *pos;
            *clock_anchor = Instant::now();
            *playing = true;
        }
        Command::Pause => {
            if *playing {
                *pos = *pos_anchor + clock_anchor.elapsed();
                *playing = false;
                if let Some(s) = sink {
                    s.flush();
                }
            }
        }
        Command::Seek(to) => {
            *ended = false;
            *pos = perform_seek(dmx, vdec, adec, sink, v_queue, a_queue, eof, to, fit, link);
            *pos_anchor = *pos;
            *clock_anchor = Instant::now();
        }
        Command::Mute(m) => {
            *muted = m;
            if m && let Some(s) = sink {
                s.flush();
            }
        }
    }
    false
}

fn publish(
    link: &Link,
    playing: bool,
    ended: bool,
    position: Duration,
    duration: Option<Duration>,
) {
    link.update(|s| {
        s.ready = true;
        s.playing = playing;
        s.ended = ended;
        s.position = position;
        if let Some(d) = duration.filter(|d| !d.is_zero()) {
            s.duration = Some(d);
        }
        s.missing = None;
        s.failed = None;
    });
}
