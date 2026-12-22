//! Sound and video in the preview, played by the system's own player
//! (`scour-media`: GStreamer, Media Foundation, AVFoundation). Enough to tell
//! what a file is, not a player to watch a film in.
//!
//! **Opened by the first press, never by arriving on a row**: arrowing through
//! a folder of films starts no decoder. Leaving the row, or shutting the
//! preview, stops it. While it plays the pictures take the place of the
//! thumbnail; a tick of 33 ms brings them, and stops once it is paused.

use super::*;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::time::{Duration, Instant};

struct Playing {
    path: String,
    player: scour_show::media::Player,
    /// Ticked this long after a command while paused: the picture a seek
    /// lands on, the state it settles in.
    busy_until: Instant,
    /// A place asked for before the length was known, 0 to 1.
    seek_to: Option<f32>,
}

thread_local! {
    static NOW: RefCell<Option<Playing>> = const { RefCell::new(None) };
    static TICK: slint::Timer = slint::Timer::default();
}

const EVERY: Duration = Duration::from_millis(33);
const SETTLE: Duration = Duration::from_millis(900);

/// The row the preview is on: a sound or a video gets the bar and what it
/// says of itself, anything else none. What was playing for another row stops.
pub(crate) fn offer(w: &MainWindow, cat: &Catalogue, path: &str, ktoken: &str) {
    let here = NOW.with(|n| n.borrow().as_ref().is_some_and(|p| p.path == path));
    let kind = if matches!(ktoken, "audio" | "video") {
        ktoken
    } else {
        ""
    };
    if !here {
        stop(w);
        media_facts::offer(w, cat, path, kind);
    }
    w.set_peek_media(kind.into());
}

/// Nothing plays, and the bar is back at its start.
pub(crate) fn stop(w: &MainWindow) {
    NOW.with(|n| n.borrow_mut().take());
    TICK.with(slint::Timer::stop);
    w.set_peek_playing(false);
    w.set_peek_media_at(0.0);
    w.set_peek_media_clock(SharedString::new());
    w.set_peek_media_said(SharedString::new());
    w.set_peek_media_install(false);
}

pub(crate) fn wire(wiring: &wiring::Wiring<'_>) {
    let window = wiring.window;
    {
        let (weak, cat) = (window.as_weak(), Rc::clone(wiring.cat));
        window.on_media_toggle(move || {
            if let Some(w) = weak.upgrade() {
                toggle(&w, &cat);
            }
        });
    }
    {
        let (weak, cat) = (window.as_weak(), Rc::clone(wiring.cat));
        window.on_media_seek(move |at| {
            if let Some(w) = weak.upgrade() {
                seek(&w, &cat, at);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_media_mute(move || {
            if let Some(w) = weak.upgrade() {
                let muted = !w.get_peek_muted();
                w.set_peek_muted(muted);
                NOW.with(|n| {
                    if let Some(p) = n.borrow().as_ref() {
                        p.player.set_muted(muted);
                    }
                });
            }
        });
    }
    {
        let (weak, cat) = (window.as_weak(), Rc::clone(wiring.cat));
        window.on_media_install(move || {
            if let Some(w) = weak.upgrade() {
                install(&w, &cat);
            }
        });
    }
}

/// The pictures no larger than the panel shows them, at the screen's scale;
/// a film made full no larger than 1920 a side, which is what is copied.
fn fit(w: &MainWindow) -> (u32, u32) {
    let px = shot_px(w).min(1920);
    (px, px)
}

/// Made full or back while a file is open: opened again at the new size,
/// where it was, playing if it played. `false` when nothing is open.
pub(crate) fn refit(w: &MainWindow, cat: &Rc<RefCell<Rc<Catalogue>>>) -> bool {
    let reopened = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let Some(p) = n.as_mut() else {
            return false;
        };
        let s = p.player.status();
        let mut fresh = open(w, &p.path);
        if let Some(d) = s.duration.filter(|d| !d.is_zero()) {
            fresh.seek_to = Some((s.position.as_secs_f64() / d.as_secs_f64()) as f32);
        }
        if s.playing {
            fresh.player.play();
        }
        *p = fresh;
        true
    });
    if reopened {
        run(w, cat);
    }
    reopened
}

fn open(w: &MainWindow, path: &str) -> Playing {
    let target = crate::archive_extract::staged_preview_path(path, "media")
        .unwrap_or_else(|| scour_core::path::to_path(path));
    let player = scour_show::media::Player::open(&target, fit(w));
    player.set_muted(w.get_peek_muted());
    Playing {
        path: path.to_owned(),
        player,
        busy_until: Instant::now() + SETTLE,
        seek_to: None,
    }
}

fn toggle(w: &MainWindow, cat: &Rc<RefCell<Rc<Catalogue>>>) {
    let path = w.get_peek_path().to_string();
    if path.is_empty() {
        return;
    }
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        match n.as_mut() {
            Some(p) if p.path == path => {
                if p.player.status().playing {
                    p.player.pause();
                } else {
                    p.player.play();
                }
                p.busy_until = Instant::now() + SETTLE;
            }
            _ => {
                let p = open(w, &path);
                p.player.play();
                *n = Some(p);
            }
        }
    });
    // At once; the tick says what it really is.
    w.set_peek_playing(!w.get_peek_playing());
    run(w, cat);
}

fn seek(w: &MainWindow, cat: &Rc<RefCell<Rc<Catalogue>>>, at: f32) {
    let path = w.get_peek_path().to_string();
    if path.is_empty() {
        return;
    }
    let at = at.clamp(0.0, 1.0);
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        if !n.as_ref().is_some_and(|p| p.path == path) {
            *n = Some(open(w, &path));
        }
        if let Some(p) = n.as_mut() {
            match p.player.status().duration {
                Some(d) => p.player.seek(d.mul_f32(at)),
                None => p.seek_to = Some(at),
            }
            p.busy_until = Instant::now() + SETTLE;
        }
    });
    w.set_peek_media_at(at);
    run(w, cat);
}

/// The desktop asked for the missing codec, off this thread; the file opened
/// again when it says it is there.
fn install(w: &MainWindow, cat: &Rc<RefCell<Rc<Catalogue>>>) {
    let detail = NOW.with(|n| {
        let s = n.borrow().as_ref()?.player.status();
        match s.failed {
            Some(scour_show::media::Failure::NoCodec(m)) => m.install,
            _ => s.missing.and_then(|m| m.install),
        }
    });
    let Some(detail) = detail else { return };
    w.set_peek_media_install(false);
    let (weak, failed) = (w.as_weak(), t(&cat.borrow(), "It could not be installed."));
    std::thread::spawn(move || {
        let done = scour_show::media::install(&detail);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if done {
                stop(&w);
            } else {
                w.set_peek_media_said(failed);
            }
        });
    });
}

fn run(w: &MainWindow, cat: &Rc<RefCell<Rc<Catalogue>>>) {
    if TICK.with(slint::Timer::running) {
        return;
    }
    let (weak, cat) = (w.as_weak(), Rc::clone(cat));
    TICK.with(|t| {
        t.start(slint::TimerMode::Repeated, EVERY, move || {
            let keep = weak.upgrade().is_some_and(|w| tick(&w, &cat.borrow()));
            if !keep {
                TICK.with(slint::Timer::stop);
            }
        });
    });
}

/// The newest picture, the clock and what is said: `false` once there is
/// nothing more to wait for.
fn tick(w: &MainWindow, cat: &Catalogue) -> bool {
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        let Some(p) = n.as_mut() else {
            return false;
        };
        if let Some(f) = p.player.take_frame() {
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(f.width, f.height);
            buf.make_mut_bytes().copy_from_slice(&f.rgba);
            w.set_peek_shot(Image::from_rgba8(buf));
            w.set_peek_has_shot(true);
        }
        let s = p.player.status();
        if s.ready
            && let (Some(at), Some(d)) = (p.seek_to, s.duration)
        {
            p.player.seek(d.mul_f32(at));
            p.seek_to = None;
            p.busy_until = Instant::now() + SETTLE;
        }
        w.set_peek_playing(s.playing);
        if let Some(d) = s.duration.filter(|d| !d.is_zero()) {
            let at = (s.position.as_secs_f64() / d.as_secs_f64()).clamp(0.0, 1.0);
            w.set_peek_media_at(at as f32);
            let clock = format!(
                "{} / {}",
                scour_show::media::clock(s.position),
                scour_show::media::clock(d)
            );
            w.set_peek_media_clock(clock.into());
        }
        let (said, install) = said(cat, &s);
        w.set_peek_media_said(said.into());
        w.set_peek_media_install(install);
        s.failed.is_none()
            && (s.playing || !s.ready || p.seek_to.is_some() || Instant::now() < p.busy_until)
    })
}

/// What the bar says under it, and whether the desktop can be asked for
/// what is missing.
fn said(cat: &Catalogue, s: &scour_show::media::Status) -> (String, bool) {
    let can = |m: &scour_show::media::Missing| m.install.is_some();
    match &s.failed {
        Some(scour_show::media::Failure::NoPlayer) => (
            t(
                cat,
                if cfg!(all(unix, not(target_vendor = "apple"))) {
                    "GStreamer is not installed, so nothing here plays sound or video."
                } else {
                    "Nothing here plays sound or video."
                },
            )
            .to_string(),
            false,
        ),
        Some(scour_show::media::Failure::NoCodec(m)) if m.what.is_empty() => (
            t(cat, "This machine has no codec for it.").to_string(),
            can(m),
        ),
        Some(scour_show::media::Failure::NoCodec(m)) => (
            t(cat, "This machine has no codec for it: {what}").replace("{what}", &m.what),
            can(m),
        ),
        Some(scour_show::media::Failure::Unreadable(why)) => (
            t(cat, "It could not be played: {why}").replace("{why}", why),
            false,
        ),
        None => match &s.missing {
            Some(m) => (
                t(cat, "Only part of it plays: this machine has no {what}.")
                    .replace("{what}", &m.what),
                can(m),
            ),
            None => (String::new(), false),
        },
    }
}
