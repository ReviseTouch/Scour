//! Media Foundation's media engine, the one Windows' own players stand on:
//! the codecs are the system's, the Store's extensions among them (HEVC, VP9,
//! AV1), and the sound goes where the system's does.
//!
//! The engine runs in frame-server mode with no Direct3D device: each new
//! picture is handed over into a WIC bitmap of the size asked for, scaled
//! by the engine, and read out as BGRA. Everything is done on this thread,
//! in its own multithreaded apartment; the engine's events come on its own
//! threads and are only noted.

mod wave;

pub(crate) use wave::waveform;

use super::{Command, Failure, Link, Missing};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnDemand, WICBitmapLockRead, WICRect,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK,
    MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION, MFCreateAttributes, MFSTARTUP_FULL,
    MFShutdown, MFStartup,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{BSTR, implement};

/// `DXGI_FORMAT_B8G8R8A8_UNORM`, without the DXGI bindings for one number.
const BGRA: u32 = 87;
/// `MF_E_TOPO_CODEC_NOT_FOUND`, and the engine's own "not supported" code.
const NO_CODEC: u32 = 0xC00D_5212;
const ERR_SRC_NOT_SUPPORTED: u16 = 4;
const TICK: Duration = Duration::from_millis(15);

/// What the engine says on its own threads, kept for this one to read.
#[derive(Default)]
struct Events {
    loaded: AtomicBool,
    ended: AtomicBool,
    failed: AtomicBool,
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    events: Arc<Events>,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, _param2: u32) -> windows::core::Result<()> {
        let e = event as i32;
        if e == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 {
            self.events.loaded.store(true, Ordering::Release);
        } else if e == MF_MEDIA_ENGINE_EVENT_ENDED.0 {
            self.events.ended.store(true, Ordering::Release);
        } else if e == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.events.failed.store(true, Ordering::Release);
        }
        Ok(())
    }
}

pub(crate) fn available() -> bool {
    true
}

pub(crate) fn run(path: &Path, fit: (u32, u32), rx: &Receiver<Command>, link: &Link) {
    // SAFETY: COM and Media Foundation for this thread alone, undone in order.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            link.fail(Failure::NoPlayer);
            return;
        }
        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
            // A Windows "N" edition without its Media Feature Pack.
            link.fail(Failure::NoPlayer);
            CoUninitialize();
            return;
        }
        match engine(path) {
            Ok((engine, events)) => {
                watch(&engine, &events, fit, rx, link);
                let _ = engine.Shutdown();
            }
            Err(e) => link.fail(Failure::Unreadable(e.message())),
        }
        let _ = MFShutdown();
        CoUninitialize();
    }
}

unsafe fn engine(path: &Path) -> windows::core::Result<(IMFMediaEngine, Arc<Events>)> {
    let events = Arc::new(Events::default());
    // SAFETY: the engine made as its documentation says, on this thread.
    unsafe {
        let factory: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
        let notify: IMFMediaEngineNotify = Notify {
            events: Arc::clone(&events),
        }
        .into();
        attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, BGRA)?;
        let engine = factory.CreateInstance(0, &attrs)?;
        engine.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
        Ok((engine, events))
    }
}

/// The bitmap the pictures are handed into, at the size they are shown.
struct Canvas {
    bitmap: IWICBitmap,
    width: u32,
    height: u32,
}

unsafe fn make_canvas(engine: &IMFMediaEngine, fit: (u32, u32)) -> Option<Canvas> {
    // SAFETY: plain calls on objects this thread made.
    unsafe {
        if !engine.HasVideo().as_bool() {
            return None;
        }
        let (mut w, mut h) = (0u32, 0u32);
        engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let scale = (f64::from(fit.0) / f64::from(w))
            .min(f64::from(fit.1) / f64::from(h))
            .min(1.0);
        let width = ((f64::from(w) * scale).round() as u32).max(1);
        let height = ((f64::from(h) * scale).round() as u32).max(1);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bitmap = wic
            .CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapCacheOnDemand,
            )
            .ok()?;
        Some(Canvas {
            bitmap,
            width,
            height,
        })
    }
}

/// The current picture into the canvas, and out of it as RGBA.
unsafe fn picture(engine: &IMFMediaEngine, c: &Canvas) -> Option<Vec<u8>> {
    // SAFETY: the canvas is this thread's; the lock is released when dropped.
    unsafe {
        let whole = RECT {
            left: 0,
            top: 0,
            right: c.width as i32,
            bottom: c.height as i32,
        };
        engine
            .TransferVideoFrame(&c.bitmap, None, &whole, None)
            .ok()?;
        let rect = WICRect {
            X: 0,
            Y: 0,
            Width: c.width as i32,
            Height: c.height as i32,
        };
        let lock = c.bitmap.Lock(&rect, WICBitmapLockRead.0 as u32).ok()?;
        let stride = lock.GetStride().ok()? as usize;
        let (mut size, mut data) = (0u32, std::ptr::null_mut());
        lock.GetDataPointer(&mut size, &mut data).ok()?;
        let row = c.width as usize * 4;
        if data.is_null()
            || stride < row
            || (size as usize) < stride * (c.height as usize - 1) + row
        {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, size as usize);
        let mut out = Vec::with_capacity(row * c.height as usize);
        for y in 0..c.height as usize {
            for px in bytes[y * stride..y * stride + row].as_chunks::<4>().0 {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        Some(out)
    }
}

unsafe fn watch(
    engine: &IMFMediaEngine,
    events: &Events,
    fit: (u32, u32),
    rx: &Receiver<Command>,
    link: &Link,
) {
    let (mut loaded, mut playing, mut owed) = (false, false, true);
    let mut canvas: Option<Canvas> = None;
    let mut last_pts = i64::MIN;
    loop {
        let waiting = playing || owed || !loaded;
        let command = if waiting {
            match rx.recv_timeout(TICK) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        // SAFETY: the engine's own calls, on this thread.
        unsafe {
            match command {
                Some(Command::Quit) => return,
                Some(Command::Play) => {
                    if engine.IsEnded().as_bool() {
                        let _ = engine.SetCurrentTime(0.0);
                    }
                    events.ended.store(false, Ordering::Release);
                    let _ = engine.Play();
                    playing = true;
                }
                Some(Command::Pause) => {
                    let _ = engine.Pause();
                    playing = false;
                }
                Some(Command::Seek(to)) => {
                    let _ = engine.SetCurrentTime(to.as_secs_f64());
                    events.ended.store(false, Ordering::Release);
                    owed = !playing;
                }
                Some(Command::Mute(m)) => {
                    let _ = engine.SetMuted(m);
                }
                None => {}
            }

            if events.failed.load(Ordering::Acquire) {
                link.fail(failure(engine));
                return;
            }
            if !loaded && events.loaded.load(Ordering::Acquire) {
                loaded = true;
                canvas = make_canvas(engine, fit);
                if canvas.is_none() {
                    owed = false;
                }
            }
            if events.ended.swap(false, Ordering::AcqRel) {
                playing = false;
            }
            // A new picture is one with a new time.
            if let Some(c) = &canvas
                && let Ok(pts) = engine.OnVideoStreamTick()
                && pts != last_pts
                && let Some(rgba) = picture(engine, c)
            {
                last_pts = pts;
                link.picture(c.width, c.height, rgba);
                owed = false;
            }

            let at = engine.GetCurrentTime();
            let length = engine.GetDuration();
            let ended = engine.IsEnded().as_bool();
            link.update(|s| {
                s.ready = loaded;
                s.playing = playing && !ended;
                s.ended = ended;
                s.position = Duration::from_secs_f64(at.max(0.0));
                if length.is_finite() && length > 0.0 {
                    s.duration = Some(Duration::from_secs_f64(length));
                }
            });
        }
    }
}

/// What the engine's error says, in the words Windows has for it.
unsafe fn failure(engine: &IMFMediaEngine) -> Failure {
    // SAFETY: a plain read of the engine's error.
    unsafe {
        let Ok(e) = engine.GetError() else {
            return Failure::Unreadable(String::new());
        };
        let code = e.GetErrorCode();
        let extended = e.GetExtendedErrorCode().err();
        let text = extended.as_ref().map(|x| x.message()).unwrap_or_default();
        let no_codec = extended
            .as_ref()
            .is_some_and(|x| x.code().0 as u32 == NO_CODEC);
        if no_codec || code == ERR_SRC_NOT_SUPPORTED {
            Failure::NoCodec(Missing {
                what: text,
                install: None,
            })
        } else {
            Failure::Unreadable(text)
        }
    }
}
