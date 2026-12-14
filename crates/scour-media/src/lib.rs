//! Sound and video played in a preview: enough to tell what a file is, not
//! a player to watch a film in. Each system plays it with what it already
//! has, and Scour carries no codec:
//!
//! | system | by | when a codec is missing |
//! |---|---|---|
//! | Linux and the BSDs | GStreamer, opened by name when a file is played | [`Failure::NoCodec`] names it; where the desktop offers to install one, [`install`] asks it |
//! | Windows | Media Foundation's media engine | as its own players: the Store's extensions |
//! | macOS | AVFoundation | MKV and WebM are not played |
//!
//! A [`Player`] runs on a thread of its own. It opens paused on the first
//! picture, scales the pictures to the size asked for, and plays the sound
//! through the system. The window takes the newest picture when it draws,
//! and never waits for one.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(all(unix, not(target_vendor = "apple")))]
mod gst;
#[cfg(all(unix, not(target_vendor = "apple")))]
use gst as system;

#[cfg(windows)]
mod mf;
#[cfg(windows)]
use mf as system;

#[cfg(target_vendor = "apple")]
mod av;
#[cfg(target_vendor = "apple")]
use av as system;

#[cfg(not(any(unix, windows)))]
mod system {
    pub(crate) fn available() -> bool {
        false
    }
    pub(crate) fn run(
        _: &std::path::Path,
        _: (u32, u32),
        _: &std::sync::mpsc::Receiver<super::Command>,
        link: &super::Link,
    ) {
        link.fail(super::Failure::NoPlayer);
    }
}

#[cfg(test)]
mod tests;
mod fallback;
mod wave;

pub use fallback::first_frame;

/// One picture of the video, RGBA, within the size asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A codec the file needs and the machine does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// What it is called, as the system names it ("H.265 (Main Profile) decoder").
    pub what: String,
    /// What [`install`] asks the desktop for, where it can be asked.
    pub install: Option<String>,
}

/// Why nothing is played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing on this machine plays media: on Linux, GStreamer is not there.
    NoPlayer,
    /// The player is there and the codec is not.
    NoCodec(Missing),
    /// The file could not be read as sound or video; the system's words.
    Unreadable(String),
}

/// Where a file being played stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Opened: its length and its streams are known, the first picture is in.
    pub ready: bool,
    pub playing: bool,
    /// Played to its end; [`Player::play`] starts it again.
    pub ended: bool,
    pub position: Duration,
    pub duration: Option<Duration>,
    /// The size its pictures come in, when it has any.
    pub video: Option<(u32, u32)>,
    /// A stream left out for want of a codec, the rest playing: a film whose
    /// sound plays and whose picture does not.
    pub missing: Option<Missing>,
    pub failed: Option<Failure>,
}

#[derive(Debug)]
enum Command {
    Play,
    Pause,
    Seek(Duration),
    Mute(bool),
    Quit,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Desired {
    pub(crate) playing: bool,
    pub(crate) muted: bool,
    pub(crate) seek: Option<Duration>,
}

#[derive(Debug, Default)]
struct Shared {
    status: Mutex<Status>,
    frame: Mutex<Option<Frame>>,
    desired: Mutex<Desired>,
}

/// What a system's player reports through.
#[derive(Debug)]
struct Link {
    shared: Arc<Shared>,
}

impl Link {
    fn update(&self, change: impl FnOnce(&mut Status)) {
        if let Ok(mut s) = self.shared.status.lock() {
            change(&mut s);
        }
    }

    fn fail(&self, why: Failure) {
        self.update(|s| {
            s.playing = false;
            s.failed = Some(why);
        });
    }

    fn take_failure(&self) -> Option<Failure> {
        self.shared.status.lock().ok()?.failed.take()
    }

    #[cfg(all(unix, not(target_vendor = "apple")))]
    fn has_video(&self) -> bool {
        self.shared
            .status
            .lock()
            .ok()
            .is_some_and(|s| s.video.is_some())
    }

    fn desired(&self) -> Desired {
        self.shared
            .desired
            .lock()
            .map(|d| *d)
            .unwrap_or_default()
    }

    fn picture(&self, width: u32, height: u32, rgba: Vec<u8>) {
        if let Ok(mut f) = self.shared.frame.lock() {
            *f = Some(Frame {
                width,
                height,
                rgba,
            });
        }
        self.update(|s| s.video = Some((width, height)));
    }
}

/// A file being played. Dropped, it stops, and its thread ends.
#[derive(Debug)]
pub struct Player {
    tx: mpsc::Sender<Command>,
    shared: Arc<Shared>,
}

impl Player {
    /// `path`, paused on its first picture, its pictures no larger than `fit`
    /// pixels. Returns at once; [`Status::ready`] says when it has opened.
    pub fn open(path: &Path, fit: (u32, u32)) -> Player {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let link = Link {
            shared: Arc::clone(&shared),
        };
        // A file that is not there, said so here: Windows' engine reports
        // it as a format it cannot play.
        if !path.is_file() {
            link.fail(Failure::Unreadable(format!(
                "{}: not found",
                path.display()
            )));
            return Player { tx, shared };
        }
        let path = path.to_path_buf();
        let fit = (fit.0.clamp(16, 4096), fit.1.clamp(16, 4096));
        let spawned = std::thread::Builder::new()
            .name("scour-media".into())
            .spawn(move || {
                system::run(&path, fit, &rx, &link);
                if let Some(why) = link.take_failure() {
                    let mut initial = link.desired();
                    let mut quit = false;
                    loop {
                        match rx.try_recv() {
                            Ok(Command::Quit) | Err(mpsc::TryRecvError::Disconnected) => {
                                quit = true;
                                break;
                            }
                            Ok(Command::Play) => initial.playing = true,
                            Ok(Command::Pause) => initial.playing = false,
                            Ok(Command::Mute(m)) => initial.muted = m,
                            Ok(Command::Seek(t)) => initial.seek = Some(t),
                            Err(mpsc::TryRecvError::Empty) => break,
                        }
                    }
                    if !quit && !fallback::run(&path, fit, initial, &rx, &link) {
                        link.fail(why);
                    }
                }
            });
        if spawned.is_err() {
            Link {
                shared: Arc::clone(&shared),
            }
            .fail(Failure::Unreadable("no thread to play it on".into()));
        }
        Player { tx, shared }
    }

    pub fn play(&self) {
        if let Ok(mut d) = self.shared.desired.lock() {
            d.playing = true;
        }
        let _ = self.tx.send(Command::Play);
    }

    pub fn pause(&self) {
        if let Ok(mut d) = self.shared.desired.lock() {
            d.playing = false;
        }
        let _ = self.tx.send(Command::Pause);
    }

    /// To the nearest picture that starts a run, which is what is quick.
    pub fn seek(&self, to: Duration) {
        if let Ok(mut d) = self.shared.desired.lock() {
            d.seek = Some(to);
        }
        let _ = self.tx.send(Command::Seek(to));
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(mut d) = self.shared.desired.lock() {
            d.muted = muted;
        }
        let _ = self.tx.send(Command::Mute(muted));
    }

    pub fn status(&self) -> Status {
        self.shared
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// The newest picture, taken: the next call has one only when a newer
    /// one has come.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.lock().ok()?.take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Quit);
    }
}

/// Whether this machine has a way to play media at all (system or pure-Rust fallback).
pub const fn available() -> bool {
    true
}

/// Ask the desktop to install a missing codec ([`Missing::install`]), and
/// wait for it: `true` when it says it did. Linux only, and only where the
/// distribution provides the helper (PackageKit's); call it off the UI
/// thread.
pub fn install(detail: &str) -> bool {
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        gst::install(detail)
    }
    #[cfg(not(all(unix, not(target_vendor = "apple"))))]
    {
        let _ = detail;
        false
    }
}

/// A sound's loudness along its length, `buckets` values from 0 to 1, the
/// file decoded by the system first and by pure Rust when the system lacks a
/// player or codec. `None` when undecodable, past the deadline, or once `stop`
/// is set. Call it off the UI thread.
pub fn waveform(path: &Path, buckets: usize, stop: &AtomicBool) -> Option<Vec<f32>> {
    #[cfg(any(windows, all(unix, not(target_vendor = "apple"))))]
    if let Some(w) = system::waveform(path, buckets, stop) {
        return Some(w);
    }
    fallback::waveform(path, buckets, stop)
}

/// `1:05`, `12:40`, `1:02:03`: a position as a player's clock shows it.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
