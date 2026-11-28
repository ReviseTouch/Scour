//! AVFoundation: an `AVPlayer` plays the file, its sound through the system,
//! and an `AVPlayerItemVideoOutput` hands its pictures over as BGRA pixel
//! buffers, scaled to the size asked for. MKV and WebM are not among what it
//! opens; they fail as files it cannot read.
//!
//! Spoken to through the Objective-C runtime with `objc2`, which is in the
//! tree already, so no binding crate is added. **Written without a Mac to run
//! it on**: it is compiled for both of macOS's targets and not yet run.

use super::{Command, Failure, Link, Missing};
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, MessageReceiver};
use objc2::{class, msg_send, sel};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

// SAFETY: CoreMedia's `CMTime`, an unnamed struct of these four fields.
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING],
    );
}

// SAFETY: a pointer to the struct above.
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

// SAFETY: CoreGraphics' `CGSize` on 64-bit targets.
unsafe impl Encode for CGSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

/// A `CVPixelBufferRef`, typed as the runtime describes it, so the message
/// that returns one is checked against the method's own signature.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct PixelBuffer(*mut c_void);

// SAFETY: `^{__CVBuffer=}`, an opaque CoreFoundation pointer.
unsafe impl Encode for PixelBuffer {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMTimeGetSeconds(time: CMTime) -> f64;
    fn CMTimeMakeWithSeconds(seconds: f64, preferred_timescale: i32) -> CMTime;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: *const AnyObject;
    static kCVPixelBufferWidthKey: *const AnyObject;
    static kCVPixelBufferHeightKey: *const AnyObject;
    fn CVPixelBufferLockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: *mut c_void) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetWidth(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(buffer: *mut c_void) -> usize;
    fn CVBufferRelease(buffer: *mut c_void);
}

/// `kCVPixelFormatType_32BGRA`, the four characters `BGRA`.
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const READ_ONLY: u64 = 1;
/// `AVPlayerItemStatus`.
const READY: isize = 1;
const FAILED: isize = 2;
/// `AVErrorFileFormatNotRecognized`, `AVErrorDecoderNotFound`,
/// `AVErrorFormatUnsupported`: what a codec or a container it lacks says.
const NOT_PLAYABLE: [isize; 3] = [-11828, -11833, -11821];
const TICK: Duration = Duration::from_millis(15);

pub(crate) fn available() -> bool {
    AnyClass::get(c"AVPlayer").is_some()
}

pub(crate) fn run(path: &Path, fit: (u32, u32), rx: &Receiver<Command>, link: &Link) {
    // SAFETY: AVFoundation's documented calls, each on objects made here.
    unsafe { play(path, fit, rx, link) }
}

unsafe fn nsstring(s: &str) -> Option<Retained<AnyObject>> {
    let s = CString::new(s).ok()?;
    // SAFETY: a NUL-ended UTF-8 string.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: s.as_ptr()] }
}

unsafe fn text_of(s: Option<Retained<AnyObject>>) -> String {
    let Some(s) = s else { return String::new() };
    // SAFETY: an NSString's own UTF-8, copied before the pool drains.
    unsafe {
        let p: *const c_char = msg_send![&*s, UTF8String];
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

unsafe fn play(path: &Path, fit: (u32, u32), rx: &Receiver<Command>, link: &Link) {
    if !available() {
        link.fail(Failure::NoPlayer);
        return;
    }
    // SAFETY: as `run` says.
    let made = autoreleasepool(|_| unsafe {
        let s = nsstring(&path.to_string_lossy())?;
        let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), fileURLWithPath: &*s];
        let url = url?;
        let item: Option<Retained<AnyObject>> =
            msg_send![class!(AVPlayerItem), playerItemWithURL: &*url];
        let item = item?;
        let player: Option<Retained<AnyObject>> =
            msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
        Some((item, player?))
    });
    let Some((item, player)) = made else {
        link.fail(Failure::Unreadable(path.display().to_string()));
        return;
    };
    // SAFETY: as `run` says.
    unsafe { watch(&item, &player, fit, rx, link) };
    // SAFETY: stopped before it goes.
    unsafe {
        let _: () = msg_send![&*player, pause];
    }
}

unsafe fn watch(
    item: &AnyObject,
    player: &AnyObject,
    fit: (u32, u32),
    rx: &Receiver<Command>,
    link: &Link,
) {
    let (mut ready, mut playing, mut owed, mut ended) = (false, false, true, false);
    let mut output: Option<Retained<AnyObject>> = None;
    loop {
        let waiting = playing || owed || !ready;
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
        let go_on = autoreleasepool(|_| {
            // SAFETY: the player's own methods, with the types they declare.
            unsafe {
                match command {
                    Some(Command::Quit) => return false,
                    Some(Command::Play) => {
                        if ended {
                            seek(player, 0.0);
                            ended = false;
                        }
                        let _: () = msg_send![player, play];
                        playing = true;
                    }
                    Some(Command::Pause) => {
                        let _: () = msg_send![player, pause];
                        playing = false;
                    }
                    Some(Command::Seek(to)) => {
                        seek(player, to.as_secs_f64());
                        ended = false;
                        owed = !playing;
                    }
                    Some(Command::Mute(m)) => {
                        let _: () = msg_send![player, setMuted: Bool::new(m)];
                    }
                    None => {}
                }

                let status: isize = msg_send![item, status];
                if status == FAILED {
                    let error: Option<Retained<AnyObject>> = msg_send![item, error];
                    let code: isize = error.as_ref().map_or(0, |e| msg_send![&**e, code]);
                    let words: Option<Retained<AnyObject>> = error
                        .as_ref()
                        .and_then(|e| msg_send![&**e, localizedDescription]);
                    let words = text_of(words);
                    link.fail(if NOT_PLAYABLE.contains(&code) {
                        Failure::NoCodec(Missing {
                            what: words,
                            install: None,
                        })
                    } else {
                        Failure::Unreadable(words)
                    });
                    return false;
                }
                if status == READY && !ready {
                    ready = true;
                    output = video_output(item, fit);
                    if output.is_none() {
                        owed = false;
                    }
                }

                let now: CMTime = msg_send![item, currentTime];
                if let Some(out) = &output {
                    let fresh: Bool = msg_send![&**out, hasNewPixelBufferForItemTime: now];
                    if fresh.as_bool() {
                        // `copy…` but not an object: sent as it is, the
                        // buffer given over (+1) and released once read.
                        let pb: PixelBuffer = (&**out).send_message(
                            sel!(copyPixelBufferForItemTime:itemTimeForDisplay:),
                            (now, std::ptr::null_mut::<CMTime>()),
                        );
                        if let Some((w, h, rgba)) = picture(pb) {
                            link.picture(w, h, rgba);
                            owed = false;
                        }
                    }
                }

                let at = CMTimeGetSeconds(now);
                let length: CMTime = msg_send![item, duration];
                let length = CMTimeGetSeconds(length);
                let rate: f32 = msg_send![player, rate];
                if playing && rate == 0.0 && length.is_finite() && at >= length - 0.05 {
                    (playing, ended) = (false, true);
                }
                link.update(|s| {
                    s.ready = ready;
                    s.playing = playing;
                    s.ended = ended;
                    s.position =
                        Duration::from_secs_f64(if at.is_finite() { at.max(0.0) } else { 0.0 });
                    if length.is_finite() && length > 0.0 {
                        s.duration = Some(Duration::from_secs_f64(length));
                    }
                });
                true
            }
        });
        if !go_on {
            return;
        }
    }
}

unsafe fn seek(player: &AnyObject, seconds: f64) {
    // SAFETY: `seekToTime:` with a CMTime.
    unsafe {
        let to = CMTimeMakeWithSeconds(seconds, 600);
        let _: () = msg_send![player, seekToTime: to];
    }
}

/// An output for the item's pictures at the size they are shown, or none
/// for a file with no picture.
unsafe fn video_output(item: &AnyObject, fit: (u32, u32)) -> Option<Retained<AnyObject>> {
    // SAFETY: the item's size, and an output made and added as documented.
    unsafe {
        let size: CGSize = msg_send![item, presentationSize];
        if !(size.width > 0.0 && size.height > 0.0) {
            return None;
        }
        let scale = (f64::from(fit.0) / size.width)
            .min(f64::from(fit.1) / size.height)
            .min(1.0);
        let w = ((size.width * scale).round() as u32).max(1);
        let h = ((size.height * scale).round() as u32).max(1);
        let number = |n: u32| -> Option<Retained<AnyObject>> {
            msg_send![class!(NSNumber), numberWithUnsignedInt: n]
        };
        let values = [number(BGRA)?, number(w)?, number(h)?];
        let values: [*const AnyObject; 3] = [&*values[0], &*values[1], &*values[2]];
        let keys = [
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
        ];
        let attrs: Option<Retained<AnyObject>> = msg_send![
            class!(NSDictionary),
            dictionaryWithObjects: values.as_ptr(),
            forKeys: keys.as_ptr(),
            count: 3usize
        ];
        let attrs = attrs?;
        let fresh: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
        let out: Option<Retained<AnyObject>> =
            msg_send![fresh, initWithPixelBufferAttributes: &*attrs];
        let out = out?;
        let _: () = msg_send![item, addOutput: &*out];
        Some(out)
    }
}

/// A pixel buffer's BGRA as RGBA, and the buffer let go.
unsafe fn picture(pb: PixelBuffer) -> Option<(u32, u32, Vec<u8>)> {
    let pb = pb.0;
    if pb.is_null() {
        return None;
    }
    // SAFETY: a buffer this thread was given (+1), locked while read.
    unsafe {
        let out = if CVPixelBufferLockBaseAddress(pb, READ_ONLY) == 0 {
            let (w, h) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb));
            let stride = CVPixelBufferGetBytesPerRow(pb);
            let base = CVPixelBufferGetBaseAddress(pb);
            let got = (!base.is_null() && w > 0 && h > 0 && stride >= w * 4).then(|| {
                let bytes = std::slice::from_raw_parts(base, stride * h);
                let mut rgba = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    for px in bytes[y * stride..y * stride + w * 4].as_chunks::<4>().0 {
                        rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                    }
                }
                (w as u32, h as u32, rgba)
            });
            CVPixelBufferUnlockBaseAddress(pb, READ_ONLY);
            got
        } else {
            None
        };
        CVBufferRelease(pb);
        out
    }
}
