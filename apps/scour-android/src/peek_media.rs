//! Media playback for Android previews: tries Android's native `MediaPlayer` +
//! `MediaCodec` first (`scour_device::Player`) and falls back immediately to
//! `scour-media`'s pure-Rust video/audio decoders + AAudio output.

use scour_device::{Frames, Picture, Player as SystemPlayer};
use scour_show::media::Player as PurePlayer;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) enum MediaPlay {
    System(SystemPlayer),
    Pure(PureHandle),
}

pub(crate) struct PureHandle {
    player: Arc<PurePlayer>,
    seen: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
}

impl PureHandle {
    pub(crate) fn open(path: &Path, mut frames: Option<Frames>, edge: u32) -> Result<Self, String> {
        let player = Arc::new(PurePlayer::open(path, (edge, edge)));
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let st = player.status();
            if let Some(f) = st.failed {
                return Err(format!("{f:?}"));
            }
            if st.ready {
                break;
            }
            if Instant::now() >= deadline {
                return Err("timed out opening media".into());
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        let seen = Arc::new(AtomicU64::new(0));
        if let Some(first) = player.take_frame()
            && let Some(cb) = frames.as_mut()
        {
            seen.fetch_add(1, Ordering::Relaxed);
            cb(Picture {
                width: first.width,
                height: first.height,
                rgba: first.rgba,
            });
        }
        let stop = Arc::new(AtomicBool::new(false));
        let pump = frames.map(|mut cb| {
            let p = Arc::clone(&player);
            let s = Arc::clone(&seen);
            let quit = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !quit.load(Ordering::Relaxed) {
                    if let Some(f) = p.take_frame() {
                        s.fetch_add(1, Ordering::Relaxed);
                        cb(Picture {
                            width: f.width,
                            height: f.height,
                            rgba: f.rgba,
                        });
                    } else {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            })
        });
        Ok(Self {
            player,
            seen,
            stop,
            pump,
        })
    }
}

impl Drop for PureHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.pump.take() {
            let _ = h.join();
        }
    }
}

impl MediaPlay {
    /// Tries Android's hardware/system player first; falls back immediately to
    /// pure-Rust `scour-media` when the system rejects the container or codec.
    pub(crate) fn open(
        path: &Path,
        mut frames: Option<Frames>,
        fallback_frames: Option<Frames>,
        edge: u32,
    ) -> Result<Self, String> {
        match SystemPlayer::open(path, frames.take(), edge) {
            Ok(sys) => Ok(Self::System(sys)),
            Err(_) => PureHandle::open(path, fallback_frames, edge).map(Self::Pure),
        }
    }

    pub(crate) fn open_pure(
        path: &Path,
        frames: Option<Frames>,
        edge: u32,
    ) -> Result<Self, String> {
        PureHandle::open(path, frames, edge).map(Self::Pure)
    }

    pub(crate) fn is_system(&self) -> bool {
        matches!(self, Self::System(_))
    }

    pub(crate) fn play(&self) {
        match self {
            Self::System(p) => p.play(),
            Self::Pure(p) => p.player.play(),
        }
    }

    pub(crate) fn pause(&self) {
        match self {
            Self::System(p) => p.pause(),
            Self::Pure(p) => p.player.pause(),
        }
    }

    pub(crate) fn seek(&self, millis: u64) {
        match self {
            Self::System(p) => p.seek(millis),
            Self::Pure(p) => p.player.seek(Duration::from_millis(millis)),
        }
    }

    pub(crate) fn mute(&self, on: bool) {
        match self {
            Self::System(p) => p.mute(on),
            Self::Pure(p) => p.player.set_muted(on),
        }
    }

    pub(crate) fn position(&self) -> u64 {
        match self {
            Self::System(p) => p.position(),
            Self::Pure(p) => p.player.status().position.as_millis() as u64,
        }
    }

    pub(crate) fn length(&self) -> u64 {
        match self {
            Self::System(p) => p.length(),
            Self::Pure(p) => p
                .player
                .status()
                .duration
                .map_or(0, |d| d.as_millis() as u64),
        }
    }

    pub(crate) fn playing(&self) -> bool {
        match self {
            Self::System(p) => p.playing(),
            Self::Pure(p) => {
                let st = p.player.status();
                st.playing && !st.ended
            }
        }
    }

    pub(crate) fn set_edge(&self, edge: u32) {
        if let Self::System(p) = self {
            p.set_edge(edge);
        }
    }

    pub(crate) fn frames(&self) -> u64 {
        match self {
            Self::System(p) => p.frames(),
            Self::Pure(p) => p.seen.load(Ordering::Relaxed),
        }
    }
}
