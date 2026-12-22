//! A sound decoded as fast as it goes, for its waveform: Media Foundation's
//! source reader, its first sound stream as 32-bit float.

use crate::wave::Peaks;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSourceReader, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
    MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFSTARTUP_FULL, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

/// Past this a sound is too long to be drawn whole on the way.
const BUDGET: Duration = Duration::from_secs(8);

pub(crate) fn waveform(path: &Path, buckets: usize, stop: &AtomicBool) -> Option<Vec<f32>> {
    // SAFETY: COM and Media Foundation for this thread alone, undone in order.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return None;
        }
        let out = if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok() {
            let out = decode(path, stop)
                .ok()
                .flatten()
                .and_then(|p| p.finish(buckets));
            let _ = MFShutdown();
            out
        } else {
            None
        };
        CoUninitialize();
        out
    }
}

unsafe fn decode(path: &Path, stop: &AtomicBool) -> windows::core::Result<Option<Peaks>> {
    let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: the reader made and read on this thread, as documented.
    unsafe {
        let reader: IMFSourceReader =
            MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(audio, true)?;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(audio, None, &want)?;
        let got = reader.GetCurrentMediaType(audio)?;
        let channels = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
        let mut peaks = Peaks::new(rate, channels);
        let began = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) || began.elapsed() > BUDGET {
                return Ok(None);
            }
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                add(&sample, &mut peaks)?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(Some(peaks));
            }
        }
    }
}

unsafe fn add(sample: &IMFSample, peaks: &mut Peaks) -> windows::core::Result<()> {
    // SAFETY: the buffer is locked while it is read, and unlocked after.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut data, None, Some(&mut len))?;
        if !data.is_null() {
            let bytes = std::slice::from_raw_parts(data, len as usize);
            let samples: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| f32::from_le_bytes(b))
                .collect();
            peaks.push(&samples);
        }
        buffer.Unlock()
    }
}
