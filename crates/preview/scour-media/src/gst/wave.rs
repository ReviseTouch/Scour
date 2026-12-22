//! A sound decoded as fast as it goes, for its waveform: `playbin` with its
//! sound alone, mixed to one channel, into an appsink that keeps no time.

use super::{
    MAP_READ, MESSAGE_EOS, MESSAGE_ERROR, MapInfo, Message, Pipeline, STATE_PLAYING, api, owned,
};
use crate::wave::Peaks;
use std::ffi::{CString, c_char, c_int};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// `GstPlayFlags`: the sound, no picture, no subtitles.
const SOUND_ONLY: c_int = 1 << 1;
const WAIT_NS: u64 = 100_000_000;
/// Past this a sound is too long to be drawn whole on the way.
const BUDGET: Duration = Duration::from_secs(8);

pub(crate) fn waveform(path: &Path, buckets: usize, stop: &AtomicBool) -> Option<Vec<f32>> {
    use std::os::unix::ffi::OsStrExt;
    let api = api()?;
    let file = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: GStreamer's calls, on objects this function makes and owns.
    unsafe {
        let uri = owned(
            api,
            (api.filename_to_uri)(file.as_ptr(), std::ptr::null_mut()),
        )?;
        let uri = CString::new(uri).ok()?;
        let playbin = (api.factory_make)(c"playbin".as_ptr(), std::ptr::null());
        if playbin.is_null() {
            return None;
        }
        let mut p = Pipeline {
            api,
            playbin,
            sink: std::ptr::null_mut(),
            bus: std::ptr::null_mut(),
        };
        let desc = c"audioconvert ! audio/x-raw,format=F32LE,layout=interleaved,channels=1 ! \
                     appsink name=pcm sync=false max-buffers=32";
        let bin = (api.parse_bin)(desc.as_ptr(), 1, std::ptr::null_mut());
        if bin.is_null() {
            return None;
        }
        p.sink = (api.bin_get_by_name)(bin, c"pcm".as_ptr());
        (api.object_set)(
            playbin,
            c"uri".as_ptr(),
            uri.as_ptr(),
            c"audio-sink".as_ptr(),
            bin,
            c"flags".as_ptr(),
            SOUND_ONLY,
            std::ptr::null::<c_char>(),
        );
        p.bus = (api.get_bus)(playbin);
        if p.bus.is_null() || p.sink.is_null() {
            return None;
        }
        (api.set_state)(playbin, STATE_PLAYING);
        let began = Instant::now();
        let mut peaks: Option<Peaks> = None;
        while !stop.load(Ordering::Relaxed) && began.elapsed() < BUDGET {
            let sample = (api.pull_sample)(p.sink, WAIT_NS);
            if !sample.is_null() {
                add(&p, sample, &mut peaks);
                (api.mini_object_unref)(sample);
                continue;
            }
            // Nothing came: the end, or a failure, says so on the bus.
            let m = (api.pop_filtered)(p.bus, MESSAGE_EOS | MESSAGE_ERROR);
            if m.is_null() {
                continue;
            }
            let kind = (*m.cast::<Message>()).kind;
            (api.mini_object_unref)(m);
            return if kind == MESSAGE_EOS {
                peaks?.finish(buckets)
            } else {
                None
            };
        }
        None
    }
}

/// One buffer of samples; the first says the rate.
unsafe fn add(p: &Pipeline, sample: super::P, peaks: &mut Option<Peaks>) {
    let api = p.api;
    // SAFETY: the caps and the buffer belong to the sample, which is held.
    unsafe {
        if peaks.is_none() {
            let caps = (api.sample_get_caps)(sample);
            let s = if caps.is_null() {
                std::ptr::null_mut()
            } else {
                (api.caps_get_structure)(caps, 0)
            };
            let mut rate = 0;
            if s.is_null() || (api.structure_get_int)(s, c"rate".as_ptr(), &mut rate) == 0 {
                return;
            }
            *peaks = Some(Peaks::new(rate.max(1) as u32, 1));
        }
        let buffer = (api.sample_get_buffer)(sample);
        let mut map: MapInfo = std::mem::zeroed();
        if buffer.is_null() || (api.buffer_map)(buffer, &mut map, MAP_READ) == 0 {
            return;
        }
        if !map.data.is_null()
            && let Some(peaks) = peaks.as_mut()
        {
            // Copied out: a buffer's memory need not be aligned for f32.
            let bytes = std::slice::from_raw_parts(map.data, map.size);
            let samples: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| f32::from_le_bytes(b))
                .collect();
            peaks.push(&samples);
        }
        (api.buffer_unmap)(buffer, &mut map);
    }
}
