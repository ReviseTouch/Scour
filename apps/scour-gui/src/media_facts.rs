//! What a sound or a video says about itself, above its bar — title, artist,
//! album, length, codec, its languages — its cover where no picture stands,
//! and a sound's waveform in its track. Read off this thread (`scour_show::tags`,
//! `scour_show::media::waveform`); what comes for a row already left is dropped.

use super::*;
use slint::{ModelRc, SharedString, VecModel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bars in a waveform made full; the panel shows them three to a bar, about
/// two pixels and a gap each in its 380 pixels.
const BARS: usize = 192;
const PANEL_POOL: usize = 3;
/// A row arrowed past in less draws no waveform.
const DWELL: Duration = Duration::from_millis(350);
/// A sound longer than this is a recording, not a song: no waveform is drawn.
const LONGEST: Duration = Duration::from_secs(20 * 60);

/// The waveform being drawn, to be stopped when the row changes.
static DRAWING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
/// The last one drawn, for its row shown again — the preview made full.
static DRAWN: Mutex<Option<(String, Vec<f32>)>> = Mutex::new(None);

/// The words the answer is put in, taken from the catalogue before it is read.
struct Words {
    sound: String,
    subtitles: String,
    kbps: String,
}

/// What the window shows, made off its thread.
struct Shown {
    title: String,
    line: String,
    facts: String,
    langs: String,
    length: Option<Duration>,
    cover: Option<pixels::RgbaBuf>,
}

/// A new row: what the last one said is taken away, and this one's is read.
pub(crate) fn offer(w: &MainWindow, cat: &Catalogue, path: &str, kind: &str) {
    if let Ok(mut d) = DRAWING.lock()
        && let Some(stop) = d.take()
    {
        stop.store(true, Ordering::Relaxed);
    }
    w.set_peek_tag_title(SharedString::new());
    w.set_peek_tag_line(SharedString::new());
    w.set_peek_tag_facts(SharedString::new());
    w.set_peek_tag_langs(SharedString::new());
    w.set_peek_wave(ModelRc::default());
    if kind.is_empty() || path.is_empty() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut d) = DRAWING.lock() {
        *d = Some(Arc::clone(&stop));
    }
    let words = Words {
        sound: t(cat, "Sound: {langs}").to_string(),
        subtitles: t(cat, "Subtitles: {langs}").to_string(),
        kbps: t(cat, "{n} kbit/s").to_string(),
    };
    let px = shot_px(w);
    let (weak, path, sound) = (w.as_weak(), path.to_owned(), kind == "audio");
    let began = Instant::now();
    let _ = std::thread::Builder::new()
        .name("scour-tags".into())
        .spawn(move || {
            if scour_core::path::split_archive_member(&path).is_some() {
                std::thread::sleep(DWELL.saturating_sub(began.elapsed()));
                if stop.load(Ordering::Relaxed) {
                    return;
                }
            }
            let Some((native, _scoped)) = crate::archive_extract::scoped_preview_path(&path) else {
                return;
            };
            let shown = read(&native, &words, sound, px);
            let length = shown.length;
            let p = path.clone();
            let _ = weak.upgrade_in_event_loop(move |w| show(&w, &p, shown));
            if !sound || length.is_none_or(|l| l > LONGEST) {
                return;
            }
            let drawn = DRAWN
                .lock()
                .ok()
                .and_then(|d| d.clone())
                .filter(|(p, _)| *p == path);
            let bars = match drawn {
                Some((_, bars)) => Some(bars),
                None => {
                    std::thread::sleep(DWELL.saturating_sub(began.elapsed()));
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let bars = scour_show::media::waveform(&native, BARS, &stop);
                    if let (Some(b), Ok(mut d)) = (&bars, DRAWN.lock()) {
                        *d = Some((path.clone(), b.clone()));
                    }
                    bars
                }
            };
            if let Some(bars) = bars {
                let _ = weak.upgrade_in_event_loop(move |w| {
                    if w.get_peek_path() == path.as_str() {
                        put_wave(&w, &bars);
                    }
                });
            }
        });
}

/// Made full or back: the waveform drawn at the other size.
pub(crate) fn refit(w: &MainWindow) {
    let drawn = DRAWN.lock().ok().and_then(|d| d.clone());
    if let Some((path, bars)) = drawn
        && w.get_peek_path() == path.as_str()
    {
        put_wave(w, &bars);
    }
}

fn put_wave(w: &MainWindow, bars: &[f32]) {
    let shown: Vec<f32> = if w.get_peek_full() {
        bars.to_vec()
    } else {
        bars.chunks(PANEL_POOL)
            .map(|c| c.iter().copied().fold(0.0, f32::max))
            .collect()
    };
    w.set_peek_wave(ModelRc::new(VecModel::from(shown)));
}

fn show(w: &MainWindow, path: &str, s: Shown) {
    if w.get_peek_path() != path {
        return;
    }
    w.set_peek_tag_title(s.title.into());
    w.set_peek_tag_line(s.line.into());
    w.set_peek_tag_facts(s.facts.into());
    w.set_peek_tag_langs(s.langs.into());
    if let Some(cover) = s.cover
        && !w.get_peek_has_shot()
    {
        w.set_peek_shot(slint::Image::from_rgba8(cover));
        w.set_peek_has_shot(true);
    }
    // The length on the clock before the first press.
    if let Some(d) = s.length
        && !w.get_peek_playing()
        && w.get_peek_media_clock().is_empty()
    {
        w.set_peek_media_clock(scour_show::media::clock(d).into());
    }
}

fn read(path: &std::path::Path, words: &Words, sound: bool, px: u32) -> Shown {
    let mut info = scour_show::tags::read(path).unwrap_or_default();
    let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    let picture = info.picture.take();
    let cover = picture
        .as_ref()
        .and_then(|p| scour_show::picture::from_bytes(&p.data, px))
        .and_then(pixels::of);
    let mut shown = if sound {
        let held = picture.map_or(0, |p| p.data.len() as u64);
        sound_lines(&info, bytes.saturating_sub(held), words)
    } else {
        video_lines(&info, path, words)
    };
    shown.cover = cover;
    shown
}

fn joined(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `2015-11-20` as `2015`; what is not a date as it is written.
fn year(y: Option<&str>) -> String {
    let y = y.unwrap_or("");
    match y.get(..4) {
        Some(head) if head.bytes().all(|b| b.is_ascii_digit()) => head.to_owned(),
        _ => y.to_owned(),
    }
}

fn sound_lines(info: &scour_show::tags::Info, sound_bytes: u64, words: &Words) -> Shown {
    let length = info.duration.filter(|d| !d.is_zero());
    let codec = info
        .first(scour_show::tags::Kind::Audio)
        .map(|s| s.codec.clone());
    let lossy = codec
        .as_deref()
        .is_some_and(|c| matches!(c, "MP3" | "MP2" | "AAC" | "Vorbis" | "Opus"));
    let kbps = match length {
        Some(d) if lossy => {
            let n = (sound_bytes as f64 * 8.0 / d.as_secs_f64() / 1000.0).round();
            words.kbps.replace("{n}", &format!("{n}"))
        }
        _ => String::new(),
    };
    Shown {
        title: info.title.clone().unwrap_or_default(),
        line: joined(&[
            info.artist.clone().unwrap_or_default(),
            info.album.clone().unwrap_or_default(),
            year(info.year.as_deref()),
        ]),
        facts: joined(&[
            length.map(scour_show::media::clock).unwrap_or_default(),
            codec.unwrap_or_default(),
            kbps,
        ]),
        langs: String::new(),
        length,
        cover: None,
    }
}

fn video_lines(info: &scour_show::tags::Info, path: &std::path::Path, words: &Words) -> Shown {
    use scour_show::tags::Kind;
    let length = info.duration.filter(|d| !d.is_zero());
    let video = info.first(Kind::Video);
    let langs = |kind: Kind, template: &str| {
        let count = info.streams.iter().filter(|s| s.kind == kind).count();
        let named = info.languages(kind);
        let said = if named.is_empty() && count > 0 {
            count.to_string()
        } else {
            named
                .iter()
                .map(|l| l.to_uppercase())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if said.is_empty() {
            String::new()
        } else {
            template.replace("{langs}", &said)
        }
    };
    // A title that only repeats the file's name says nothing.
    let fold = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let stem = path
        .file_stem()
        .map(|s| fold(&s.to_string_lossy()))
        .unwrap_or_default();
    let title = info
        .title
        .clone()
        .filter(|t| fold(t) != stem)
        .unwrap_or_default();
    Shown {
        title,
        line: joined(&[
            info.artist.clone().unwrap_or_default(),
            year(info.year.as_deref()),
        ]),
        facts: joined(&[
            video
                .and_then(|v| v.size)
                .map(|(w, h)| format!("{w}×{h}"))
                .unwrap_or_default(),
            video.map(|v| v.codec.clone()).unwrap_or_default(),
            length.map(scour_show::media::clock).unwrap_or_default(),
        ]),
        langs: joined(&[
            langs(Kind::Audio, &words.sound),
            langs(Kind::Subtitle, &words.subtitles),
        ]),
        length,
        cover: None,
    }
}
