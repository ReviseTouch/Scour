//! A found file, the whole screen: the desktop's preview panel for a phone.
//! The service says what it is (`Request::Preview`, the panel's own); the
//! phone's system draws what the service cannot hand over as text — a
//! photo at the screen's sharpness and any stretch of it zoomed, a film's
//! frames as it plays, a PDF's pages and its words' boxes on them.
//!
//! A content search opens on its first find, marked, with the count of them
//! on top and a step to each; a name search marks the word in the name.
//! The facts — the file's, and what its kind says of itself — are a panel
//! over it. The bar at the bottom is the menu's own items.

use crate::text::Words;
use crate::{
    Act, Fact, Mark, PageShown, Peek, Phone, RailPage, TextLine, found, model, thumbs, with,
};
use scour_core::Hit;
use scour_device::{Media, PageFind, Picture, Player, Stored};
use scour_proto::{Request, Response};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A sound's cover, in pixels on its longer side.
const COVER: u32 = 720;
/// A page's width in the list of pages, and on the rail.
const PAGE: u32 = 1080;
const RAIL: u32 = 96;
/// Pages laid out, searched and put on the rail: past that, the document is
/// opened.
const PAGES_MOST: u32 = 150;
/// Pages kept drawn either side of the one in sight; the rest give their
/// memory back.
const KEPT: usize = 4;
/// How long the pages stay still before what is in sight is drawn sharper,
/// and the widest such stretch, in pixels.
const SETTLE: Duration = Duration::from_millis(250);
const SHARP_MOST: f32 = 4096.0;
/// Lines of text shown, and characters of one: a phone does not lay out a
/// minified file's single line.
const LINES: usize = 600;
const LINE_CHARS: usize = 2000;
/// Members of an archive listed.
const MEMBERS: usize = 400;
/// A film's frames on their longer side: the phone's width, and the whole
/// screen turned.
const FILM_EDGE: u32 = 1280;
const FULL_EDGE: u32 = 1920;
/// How long a film may play without a frame before it is said it cannot.
const NO_FRAMES: Duration = Duration::from_millis(2500);

/// The bar at the bottom, by [`scour_ui::menu`] id: the word on it, and its
/// glyph, the explorer's where it has one.
const FILE_ACTS: [(&str, &str, &str); 5] = [
    ("open", "Open", "M14 4h6v6M20 4l-9 9M18 14v5H5V6h5"),
    (
        "open-with",
        "Open with",
        "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
    ),
    ("send", "Share…", "M12 3v12M8 7l4-4 4 4M5 13v6h14v-6"),
    ("folder", "Show in folder", "M3 6h6l2 2h10v11H3z"),
    ("trash", "Delete", "M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"),
];
const DIR_ACTS: [(&str, &str, &str); 5] = [
    ("open", "Open", "M14 4h6v6M20 4l-9 9M18 14v5H5V6h5"),
    (
        "search-here",
        "Search here",
        "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4",
    ),
    ("copy-path", "Copy path", "M9 9h10v10H9zM5 15V5h10"),
    ("folder", "Show in folder", "M3 6h6l2 2h10v11H3z"),
    ("trash", "Delete", "M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"),
];

/// What is shown of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Reading,
    Photo,
    Text,
    Pages,
    Film,
    Sound,
    Nothing,
}

/// A find stepped to: a line of text, or a page and how far down and
/// across it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Aim {
    at: usize,
    share: f32,
    left: f32,
}

/// Where the pages were last scrolled, in the window's lengths.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Seen {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    /// A page's width at the zoom.
    page: f32,
    /// The margin and the gap between pages at the zoom.
    gap: f32,
}

/// The file shown, and what of it is drawn and playing.
pub(crate) struct Peeked {
    /// Where it is among the files found, as `State::hits` holds them.
    pub at: usize,
    pub hit: Hit,
    /// The bar's items, by menu id.
    pub acts: Vec<&'static str>,
    shown: Shown,
    /// The window's size in pixels: what a picture is decoded for.
    screen: (u32, u32),
    stored: Option<Stored>,
    pages: Rc<VecModel<PageShown>>,
    rail: Rc<VecModel<RailPage>>,
    /// Each page's height for its width.
    shares: Vec<f32>,
    drawn: Vec<bool>,
    drawing: bool,
    seen: Seen,
    /// The pages with a sharper stretch over them.
    sharpened: Vec<usize>,
    page_finds: Vec<PageFind>,
    finds: Vec<Aim>,
    find_at: usize,
    player: Option<Player>,
    /// A film's size as it is seen, turned.
    film: Option<(u32, u32)>,
    started: Option<Instant>,
    /// The still stands until the film is played or moved: the player's
    /// first frame, at the start, is a feature's black, and drawn over the
    /// still it hid it (7 December).
    held: bool,
}

/// The file being shown: a later one drops what an earlier one still reads.
static TURN: AtomicU64 = AtomicU64::new(0);
/// The stretch last asked for at a zoom: a later one drops an earlier one.
static LOOK: AtomicU64 = AtomicU64::new(0);
/// The pages' last scroll: they are drawn sharper once it is a while old.
static SETTLED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Where the player is, four times a second, while one is open.
    static TICK: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// A fact as the reading thread says it: its label already in the person's
/// words, its value, and where a press on it goes.
type Said3 = (String, String, String);

/// What was read for the file, off the window's thread.
enum Read {
    Photo {
        picture: Option<Picture>,
        stored: Option<Stored>,
        more: Vec<Said3>,
    },
    Film {
        still: Option<Picture>,
        said: Said,
        size: Option<(u32, u32)>,
        more: Vec<Said3>,
    },
    Sound {
        cover: Option<Picture>,
        said: Said,
        more: Vec<Said3>,
    },
    Text(Vec<Lined>, String),
    Pages {
        sizes: Vec<(f32, f32)>,
        n: u32,
        finds: Vec<PageFind>,
        more: Vec<Said3>,
    },
    Nothing(String),
}

/// A sound's or a video's three lines.
#[derive(Default)]
struct Said {
    title: String,
    byline: String,
    made: String,
}

/// A line: its number, and its first find as a byte range.
struct Lined {
    no: String,
    text: String,
    find: Option<(usize, usize)>,
}

/// A picker's preview has one button, the file chosen (or a folder searched
/// in): what else could be done with it is not what was asked.
const PICK_ACTS: [(&str, &str, &str); 1] = [("pick", "Choose", "M5 12.5l4.5 4.5L19 7.5")];
const PICK_DIR_ACTS: [(&str, &str, &str); 1] = [(
    "pick",
    "Search here",
    "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4",
)];

fn acts_for(is_dir: bool, picking: bool) -> &'static [(&'static str, &'static str, &'static str)] {
    match (picking, is_dir) {
        (true, false) => &PICK_ACTS,
        (true, true) => &PICK_DIR_ACTS,
        (false, true) => &DIR_ACTS,
        (false, false) => &FILE_ACTS,
    }
}

/// Shows the file at `at` among those found, and starts reading it.
pub(crate) fn open(w: &Phone, at: usize) {
    stop(w);
    let size = w.window().size();
    let screen = (size.width.max(1), size.height.max(1));
    let Some(Some((hit, terms))) = with(|s| {
        let hit = s.hits.get(at)?.clone();
        let terms = content_words(&s.query);
        let names = name_words(&s.query);
        fill_head(
            w,
            &hit,
            at,
            s.hits.len(),
            s.total,
            s.capped,
            &s.words,
            &names,
        );
        let acts = acts_for(hit.is_dir, s.pick.is_some());
        let p = w.global::<Peek>();
        p.set_acts(model(
            acts.iter()
                .map(|(_, msgid, icon)| Act {
                    icon: (*icon).into(),
                    label: s.words.get(msgid).into(),
                })
                .collect(),
        ));
        p.set_loading(s.words.get("Reading…").into());
        p.set_info_title(s.words.get("Info").into());
        p.set_finds_word(terms.join(" · ").into());
        let pages = Rc::new(VecModel::default());
        let rail = Rc::new(VecModel::default());
        p.set_pages(ModelRc::from(pages.clone()));
        p.set_rail(ModelRc::from(rail.clone()));
        // A picture's or a film's small one at once, as the list drew it:
        // the sharp one takes its place when it is read.
        if let Some(small) = s.thumbs.get(&hit.path) {
            match hit.kind {
                scour_core::Kind::Image => {
                    // Its header alone, a few milliseconds: the small one
                    // drawn at the photo's own shape, so nothing moves when
                    // the sharp one takes its place.
                    if let Some(stored) = scour_device::stored(Path::new(&hit.path)) {
                        let (w, h) = stored.upright();
                        p.set_picture_aspect(h as f32 / w.max(1) as f32);
                    }
                    p.set_picture(small);
                    p.set_shape(1);
                }
                scour_core::Kind::Video => {
                    let size = small.size();
                    if size.width > 0 {
                        p.set_film_share(size.height as f32 / size.width as f32);
                    }
                    p.set_picture(small);
                    p.set_shape(5);
                }
                _ => {}
            }
        }
        s.peek = Some(Peeked {
            at,
            hit: hit.clone(),
            acts: acts.iter().map(|(id, _, _)| *id).collect(),
            shown: Shown::Reading,
            screen,
            stored: None,
            pages,
            rail,
            shares: Vec::new(),
            drawn: Vec::new(),
            drawing: false,
            seen: Seen::default(),
            sharpened: Vec::new(),
            page_finds: Vec::new(),
            finds: Vec::new(),
            find_at: 0,
            player: None,
            film: None,
            started: None,
            held: false,
        });
        Some((hit, terms))
    }) else {
        return;
    };
    w.set_page(3);
    w.invoke_focus_keys();
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = w.as_weak();
    let language = with(|s| s.words.language()).unwrap_or_default();
    std::thread::spawn(move || {
        let words = Words::new(&language);
        let read = read(&hit, &terms, &words, screen);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if TURN.load(Ordering::SeqCst) == turn {
                show(&w, read, turn);
            }
        });
    });
}

/// The next file found, or the previous, by `step`: −1 is the one below,
/// nearer the query.
pub(crate) fn step(w: &Phone, by: isize) {
    let Some(Some(at)) = with(|s| {
        let at = s.peek.as_ref()?.at.checked_add_signed(by)?;
        (at < s.hits.len()).then_some(at)
    }) else {
        return;
    };
    open(w, at);
}

/// Back, one layer at a time: the whole screen, the facts, then the
/// preview itself.
pub(crate) fn back(w: &Phone) {
    let p = w.global::<Peek>();
    if p.get_full() {
        full_screen(w);
    } else if p.get_info() {
        p.set_info(false);
    } else {
        close(w);
    }
}

pub(crate) fn close(w: &Phone) {
    stop(w);
    TURN.fetch_add(1, Ordering::SeqCst);
    with(|s| s.peek = None);
    let p = w.global::<Peek>();
    p.set_picture(Image::default());
    p.set_sharp(Image::default());
    p.set_pages(model(Vec::new()));
    p.set_rail(model(Vec::new()));
    p.set_lines(model(Vec::new()));
    w.set_page(0);
    w.invoke_focus_keys();
    // What the system's decoders left of the preview, a screen's size, goes
    // with Java's next collection; there is little else to start one.
    std::thread::spawn(scour_device::collect);
}

/// The player stopped and let go, the screen upright again.
fn stop(w: &Phone) {
    TICK.with(|t| t.borrow_mut().take());
    with(|s| {
        if let Some(p) = s.peek.as_mut() {
            p.player = None;
        }
    });
    let p = w.global::<Peek>();
    if p.get_full() {
        scour_device::set_landscape(false);
    }
    p.set_full(false);
    p.set_info(false);
    p.set_player(false);
    p.set_playing(false);
    p.set_played(0.0);
    p.set_muted(false);
    p.set_pages_zoom(1.0);
    p.set_zoom(1.0);
    p.set_sharp(Image::default());
    p.set_cannot_play("".into());
}

/// The header, the summary and the facts: what is known without reading.
#[allow(clippy::too_many_arguments)]
fn fill_head(
    w: &Phone,
    hit: &Hit,
    at: usize,
    n: usize,
    total: u64,
    capped: bool,
    t: &Words,
    names: &[String],
) {
    let path = Path::new(&hit.path);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| hit.path.clone());
    let folder = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let volumes = scour_device::volumes();
    let short = found::short(&folder, &volumes, t);
    let mark = scour_ui::format::decimal_mark(if t.comma() { "tr" } else { "en" });
    let kind = kind_said(hit, t);
    let now = crate::now();
    let size = u64::try_from(hit.meta.size).unwrap_or(0);
    let facts = scour_ui::preview::Facts {
        folder: &short,
        kind: &kind,
        is_dir: hit.is_dir,
        size,
        items: "",
        mtime: hit.meta.mtime,
        ctime: hit.meta.ctime,
        atime: hit.meta.atime,
        mode: "",
        owner: "",
    };
    let mut summary = facts.summary(mark);
    let ago = found::ago(now, hit.meta.mtime, t);
    if !ago.is_empty() {
        summary.push(t.with(scour_ui::preview::CHANGED, &[("when", &ago)]));
    }
    // Where it is, in full, heads the list: the header says it short.
    let mut lines: Vec<Fact> = vec![Fact {
        label: t.get("Path").into(),
        value: hit.path.as_str().into(),
        ..Fact::default()
    }];
    lines.extend(
        facts
            .lines(mark)
            .into_iter()
            .filter(|(msgid, v)| *msgid != "Location" && !v.is_empty())
            .map(|(msgid, v)| Fact {
                label: t.get(msgid).into(),
                value: v.into(),
                ..Fact::default()
            }),
    );
    let rank = n - at;
    let all = format!(
        "{}{}",
        t.grouped(total.max(n as u64)),
        if capped { "+" } else { "" }
    );
    let p = w.global::<Peek>();
    p.set_name(name.as_str().into());
    let (pre, hit_part, post) = match first_find(&name, names) {
        Some((a, b)) => (&name[..a], &name[a..b], &name[b..]),
        None => ("", "", ""),
    };
    p.set_name_pre(pre.into());
    p.set_name_hit(hit_part.into());
    p.set_name_post(post.into());
    p.set_where(short.into());
    p.set_place(format!("{rank} / {all}").into());
    p.set_summary(summary.join(" · ").into());
    p.set_facts(model(lines));
    p.set_more(model(Vec::new()));
    p.set_has_next(at > 0);
    p.set_has_prev(at + 1 < n);
    p.set_shape(0);
    p.set_note("".into());
    p.set_title("".into());
    p.set_byline("".into());
    p.set_made("".into());
    p.set_lines(model(Vec::new()));
    p.set_picture(Image::default());
    p.set_picture_aspect(0.0);
    p.set_pages_said("".into());
    p.set_page_now(0);
    p.set_finds_said("".into());
    p.set_aim(-1);
    p.set_film_share(0.5625);
}

/// The kind as the reader says it, and the extension: `Belge · PDF`.
fn kind_said(hit: &Hit, t: &Words) -> String {
    let kind = t.get(hit.kind.msgid());
    let name = Path::new(&hit.path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let badge = scour_ui::format::badge_of(&name);
    if hit.is_dir || badge.is_empty() {
        kind
    } else {
        format!("{kind} · {badge}")
    }
}

/// The words a `content:` term looks for: what is marked in the text.
fn content_words(query: &str) -> Vec<String> {
    scour_ui::lens::terms(query)
        .into_iter()
        .filter(|t| t.field == Some("content") && !t.not && !t.value.trim().is_empty())
        .map(|t| t.value.trim().trim_matches('"').to_owned())
        .collect()
}

/// The words a query looks for in names: what is marked in the name. One
/// with a wildcard marks nothing, as it would mark a guess.
fn name_words(query: &str) -> Vec<String> {
    scour_ui::lens::terms(query)
        .into_iter()
        .filter(|t| (t.field.is_none() || t.field == Some("name")) && !t.not)
        .map(|t| t.value.trim().trim_matches('"').to_owned())
        .filter(|v| !v.is_empty() && !v.contains(['*', '?']))
        .collect()
}

/// Reads what the file holds, off the window's thread.
fn read(hit: &Hit, terms: &[String], t: &Words, screen: (u32, u32)) -> Read {
    let path = Path::new(&hit.path);
    if hit.is_dir {
        return Read::Nothing(String::new());
    }
    // A word processor's file is a zip too: only what the index calls an
    // archive is listed.
    if hit.kind == scour_core::Kind::Archive
        && let Ok(Some(_)) = scour_archive::format_of(path)
        && let Ok(members) = scour_archive::list(path)
    {
        return archive(&members, t);
    }
    let line = hit.found.first().and_then(|f| f.line);
    let look = match found::pool().call(Request::Preview {
        path: hit.path.clone(),
        at: None,
        line,
    }) {
        Ok(Response::Preview(look)) => look,
        _ => return Read::Nothing(t.get(scour_ui::preview::CANNOT)),
    };
    match look.shape.as_str() {
        "image" => {
            let (picture, stored) = photo(path, screen);
            Read::Photo {
                more: photo_facts(path, stored.as_ref(), t),
                picture,
                stored,
            }
        }
        "video" => {
            let played = scour_device::played(path);
            let still = film_still(path, played.as_ref().map_or(0, |p| p.millis));
            let info = scour_tags::read(path).ok();
            let size = played
                .as_ref()
                .filter(|p| p.width > 0 && p.height > 0)
                .map(|p| {
                    if p.turn % 180 == 90 {
                        (p.height, p.width)
                    } else {
                        (p.width, p.height)
                    }
                })
                .or_else(|| still.as_ref().map(|s| (s.width, s.height)));
            Read::Film {
                still,
                said: tags(info.as_ref(), Some(size.unwrap_or_default())),
                size,
                more: film_facts(played.as_ref(), info.as_ref(), size, t),
            }
        }
        "audio" => {
            let info = scour_tags::read(path).ok();
            Read::Sound {
                cover: scour_device::picture_of(path, Media::Audio, COVER),
                said: tags(info.as_ref(), None),
                more: sound_facts(info.as_ref(), t),
            }
        }
        "pdf" => match scour_device::pdf_pages(path) {
            Some(n) if n > 0 => {
                let sizes = scour_device::pdf_sizes(path, PAGES_MOST);
                let finds = scour_device::pdf_finds(path, terms, PAGES_MOST);
                Read::Pages {
                    more: pdf_facts(path, n, t),
                    sizes,
                    n,
                    finds,
                }
            }
            _ => Read::Nothing(t.get(scour_ui::preview::CANNOT)),
        },
        "text" => {
            let first = look.first_line.max(1);
            let all: Vec<&str> = look.head.lines().collect();
            let lines: Vec<Lined> = all
                .iter()
                .take(LINES)
                .enumerate()
                .map(|(i, l)| {
                    let text: String = l.replace('\t', "    ").chars().take(LINE_CHARS).collect();
                    let find = first_find(&text, terms);
                    Lined {
                        no: (first + i as u64).to_string(),
                        text,
                        find,
                    }
                })
                .collect();
            let note = if all.len() > LINES {
                t.with(
                    "the first {n} lines; open it for the rest",
                    &[("n", &LINES.to_string())],
                )
            } else if look.cut {
                t.get("the head of the file; open it for the rest")
            } else {
                String::new()
            };
            Read::Text(lines, note)
        }
        _ => Read::Nothing(t.get(scour_ui::preview::CANNOT)),
    }
}

/// The picture a film's preview stands on: a second in, or further in when
/// that one is dark. A film opens on black, and a feature's frame a second
/// in showed nothing in its black box (7 December). The system's thumbnail
/// where no frame is read.
fn film_still(path: &Path, millis: u64) -> Option<Picture> {
    let at: &[u64] = if millis > 3000 {
        &[1000, millis / 10, millis / 4]
    } else {
        &[0]
    };
    let mut first = None;
    for &at in at {
        let Some(frame) = scour_device::frame_at(path, at, FILM_EDGE) else {
            continue;
        };
        if !dark(&frame) {
            return Some(frame);
        }
        first.get_or_insert(frame);
    }
    first.or_else(|| scour_device::picture_of(path, Media::Video, FILM_EDGE))
}

/// Next to nothing is lit: of one pixel in sixty-four, fewer than eight are
/// more than near black — a speck of noise is not a picture, a title on
/// black is.
fn dark(p: &Picture) -> bool {
    p.rgba
        .chunks_exact(4)
        .step_by(64)
        .filter(|px| px[0].max(px[1]).max(px[2]) >= 40)
        .nth(7)
        .is_none()
}

/// A photo decoded for the screen: every power-of-two pixel the screen
/// cannot show skipped, turned upright. The system's thumbnail where the
/// decoder cannot read the file.
fn photo(path: &Path, screen: (u32, u32)) -> (Option<Picture>, Option<Stored>) {
    let fallback = || scour_device::picture_of(path, Media::Image, screen.0.max(screen.1));
    let Some(stored) = scour_device::stored(path) else {
        return (fallback(), None);
    };
    let (uw, uh) = stored.upright();
    let fit = (screen.0 as f32 / uw as f32)
        .min(screen.1 as f32 * 0.8 / uh as f32)
        .min(1.0);
    let sample = scour_device::sample_for(uw, (uw as f32 * fit).ceil() as u32);
    match scour_device::picture_part(path, [0, 0, stored.width, stored.height], sample) {
        Some(p) => (Some(p.oriented(stored.orientation)), Some(stored)),
        None => (fallback(), None),
    }
}

fn fact(t: &Words, msgid: &str, value: String) -> Option<Said3> {
    (!value.is_empty()).then(|| (t.get(msgid), value, String::new()))
}

/// A place as degrees, and the map it opens.
fn place_fact(t: &Words, place: Option<(f64, f64)>) -> Option<Said3> {
    let (lat, lon) = place?;
    Some((
        t.get("Location"),
        format!("{lat:.5}, {lon:.5}"),
        format!("geo:{lat},{lon}?q={lat},{lon}"),
    ))
}

/// `4000 × 3000 · 12 MP`.
fn resolution(w: u32, h: u32) -> String {
    if w == 0 || h == 0 {
        return String::new();
    }
    let mp = (w as f64 * h as f64) / 1_000_000.0;
    if mp >= 1.0 {
        format!("{w} × {h} · {} MP", mp.round())
    } else {
        format!("{w} × {h}")
    }
}

/// EXIF's `2024:05:17 14:03:22` as the facts say a date: `2024-05-17 14:03`.
fn exif_date(s: &str) -> String {
    let s = s.trim();
    if s.len() < 16 || s.starts_with("0000") {
        return String::new();
    }
    format!("{} {}", s[..10].replace(':', "-"), &s[11..16])
}

/// A film's `20240517T140322.000Z`, UTC, in the person's own time.
fn film_date(s: &str) -> String {
    let d: Vec<i64> = [(0, 4), (4, 6), (6, 8), (9, 11), (11, 13), (13, 15)]
        .iter()
        .filter_map(|&(a, b)| s.get(a..b)?.parse().ok())
        .collect();
    let [y, m, day, h, min, sec] = d[..] else {
        return String::new();
    };
    // Days from the civil date, Howard Hinnant's way.
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    scour_ui::format::stamp(days * 86_400 + h * 3600 + min * 60 + sec)
}

fn photo_facts(path: &Path, stored: Option<&Stored>, t: &Words) -> Vec<Said3> {
    let taken = scour_device::taken(path).unwrap_or_default();
    let device = if taken
        .model
        .to_lowercase()
        .starts_with(&taken.make.to_lowercase())
    {
        taken.model.clone()
    } else {
        format!("{} {}", taken.make, taken.model).trim().to_owned()
    };
    let (w, h) = stored.map(Stored::upright).unwrap_or_default();
    let exposure = [&taken.aperture, &taken.exposure, &taken.iso, &taken.focal]
        .into_iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ");
    [
        fact(t, "Taken", exif_date(&taken.when)),
        fact(t, "Camera", device),
        fact(t, "Resolution", resolution(w, h)),
        fact(t, "Exposure", exposure),
        place_fact(t, taken.place),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn film_facts(
    played: Option<&scour_device::Played>,
    info: Option<&scour_tags::Info>,
    size: Option<(u32, u32)>,
    t: &Words,
) -> Vec<Said3> {
    let codecs = info
        .map(|i| {
            i.streams
                .iter()
                .filter(|s| s.kind != scour_tags::Kind::Subtitle)
                .map(|s| s.codec.clone())
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();
    let millis = played
        .map(|p| p.millis)
        .filter(|&m| m > 0)
        .or_else(|| info.and_then(|i| i.duration).map(|d| d.as_millis() as u64))
        .unwrap_or(0);
    let (w, h) = size.unwrap_or_default();
    let fps = played.map_or(0.0, |p| p.frames_per_second);
    let bits = played.map_or(0, |p| p.bits_per_second);
    [
        fact(
            t,
            "Length",
            if millis > 0 {
                clock(Duration::from_millis(millis))
            } else {
                String::new()
            },
        ),
        fact(t, "Resolution", resolution(w, h)),
        fact(t, "Codec", codecs),
        fact(
            t,
            "Frame rate",
            if fps > 0.5 {
                t.with("{n} fps", &[("n", &format!("{}", fps.round()))])
            } else {
                String::new()
            },
        ),
        fact(
            t,
            "Bit rate",
            if bits > 0 {
                format!("{:.1} Mb/s", bits as f64 / 1_000_000.0)
            } else {
                String::new()
            },
        ),
        fact(
            t,
            "Recorded",
            played.map(|p| film_date(&p.when)).unwrap_or_default(),
        ),
        place_fact(t, played.and_then(|p| p.place)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn sound_facts(info: Option<&scour_tags::Info>, t: &Words) -> Vec<Said3> {
    let Some(i) = info else {
        return Vec::new();
    };
    let get = |v: &Option<String>| v.clone().unwrap_or_default();
    let codec = i
        .first(scour_tags::Kind::Audio)
        .map(|s| s.codec.clone())
        .unwrap_or_default();
    [
        fact(t, "Title", get(&i.title)),
        fact(t, "Artist", get(&i.artist)),
        fact(t, "Album", get(&i.album)),
        fact(t, "Year", get(&i.year)),
        fact(t, "Genre", get(&i.genre)),
        fact(t, "Track", get(&i.track)),
        fact(
            t,
            "Length",
            i.duration
                .filter(|d| !d.is_zero())
                .map(clock)
                .unwrap_or_default(),
        ),
        fact(t, "Codec", codec),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn pdf_facts(path: &Path, n: u32, t: &Words) -> Vec<Said3> {
    let (title, author) = pdf_info(path);
    [
        fact(t, "Pages", t.grouped(u64::from(n))),
        fact(t, "Title", title),
        fact(t, "Author", author),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A PDF's title and author: its Info dictionary where it is written out,
/// else its XMP. One kept in a compressed object stream is not read.
fn pdf_info(path: &Path) -> (String, String) {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let Ok(f) = std::fs::File::open(path) else {
        return Default::default();
    };
    if f.take(16 << 20).read_to_end(&mut bytes).is_err() {
        return Default::default();
    }
    let info = |key: &[u8]| -> String {
        let mut from = 0;
        while let Some(i) = find_bytes(&bytes[from..], key) {
            let at = from + i + key.len();
            from = at;
            let rest = &bytes[at..];
            let skip = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
            if let Some(s) = pdf_string(&rest[skip..]).filter(|s| !s.trim().is_empty()) {
                return s.trim().to_owned();
            }
        }
        String::new()
    };
    let xmp = |tag: &str| -> String {
        let open = format!("<dc:{tag}>");
        let Some(i) = find_bytes(&bytes, open.as_bytes()) else {
            return String::new();
        };
        let rest = &bytes[i..];
        let Some(li) = find_bytes(rest, b"<rdf:li") else {
            return String::new();
        };
        let rest = &rest[li..];
        let Some(gt) = rest.iter().position(|&b| b == b'>') else {
            return String::new();
        };
        let rest = &rest[gt + 1..];
        let end = find_bytes(rest, b"</rdf:li>").unwrap_or(0);
        String::from_utf8_lossy(&rest[..end]).trim().to_owned()
    };
    let title = Some(info(b"/Title"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| xmp("title"));
    let author = Some(info(b"/Author"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| xmp("creator"));
    (title, author)
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A PDF string, `(...)` or `<...>`, as text: UTF-16 where it begins with
/// its mark, else one byte a letter.
fn pdf_string(b: &[u8]) -> Option<String> {
    let raw: Vec<u8> = match b.first()? {
        b'(' => {
            let mut out = Vec::new();
            let mut depth = 0;
            let mut i = 1;
            while i < b.len() {
                match b[i] {
                    b'\\' if i + 1 < b.len() => {
                        i += 1;
                        match b[i] {
                            b'n' => out.push(b'\n'),
                            b'r' => out.push(b'\r'),
                            b't' => out.push(b'\t'),
                            b'b' => out.push(8),
                            b'f' => out.push(12),
                            d @ b'0'..=b'7' => {
                                let mut v = u32::from(d - b'0');
                                for _ in 0..2 {
                                    if i + 1 < b.len() && (b'0'..=b'7').contains(&b[i + 1]) {
                                        i += 1;
                                        v = v * 8 + u32::from(b[i] - b'0');
                                    }
                                }
                                out.push(v as u8);
                            }
                            b'\n' | b'\r' => {}
                            c => out.push(c),
                        }
                    }
                    b'(' => {
                        depth += 1;
                        out.push(b'(');
                    }
                    b')' if depth == 0 => break,
                    b')' => {
                        depth -= 1;
                        out.push(b')');
                    }
                    c => out.push(c),
                }
                i += 1;
            }
            out
        }
        b'<' if b.get(1) != Some(&b'<') => {
            let end = b.iter().position(|&c| c == b'>')?;
            let hex: Vec<u8> = b[1..end]
                .iter()
                .copied()
                .filter(u8::is_ascii_hexdigit)
                .collect();
            hex.chunks(2)
                .filter_map(|p| {
                    let s = std::str::from_utf8(p).ok()?;
                    u8::from_str_radix(&format!("{s:0<2}"), 16).ok()
                })
                .collect()
        }
        _ => return None,
    };
    Some(if raw.starts_with(&[0xfe, 0xff]) {
        let units: Vec<u16> = raw[2..]
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        raw.iter().map(|&c| char::from(c)).collect()
    })
}

/// An archive's members as lines: their path and size.
fn archive(members: &[scour_archive::Member], t: &Words) -> Read {
    let mark = scour_ui::format::decimal_mark(if t.comma() { "tr" } else { "en" });
    let lines = members
        .iter()
        .take(MEMBERS)
        .map(|m| Lined {
            no: String::new(),
            text: if m.dir {
                format!("{}/", m.path.trim_end_matches('/'))
            } else {
                format!("{}  ·  {}", m.path, scour_ui::format::size(m.size, mark))
            },
            find: None,
        })
        .collect();
    Read::Text(
        lines,
        t.with(
            "{n} items in the archive",
            &[("n", &t.grouped(members.len() as u64))],
        ),
    )
}

/// A sound's title, who and when, and what it is made of; a video's
/// picture size as it is shown (`film`, turned; nothing for a sound, 0 × 0
/// when unknown), codec and length. The desktop panel's lines.
fn tags(info: Option<&scour_tags::Info>, film: Option<(u32, u32)>) -> Said {
    let sound = film.is_none();
    let Some(info) = info else {
        return Said::default();
    };
    let joined = |parts: &[String]| {
        parts
            .iter()
            .filter(|p| !p.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let year = info
        .year
        .as_deref()
        .map(|y| y.get(..4).unwrap_or(y).to_owned())
        .unwrap_or_default();
    let length = info
        .duration
        .filter(|d| !d.is_zero())
        .map(clock)
        .unwrap_or_default();
    if sound {
        let codec = info
            .first(scour_tags::Kind::Audio)
            .map(|s| s.codec.clone())
            .unwrap_or_default();
        Said {
            title: info.title.clone().unwrap_or_default(),
            byline: joined(&[
                info.artist.clone().unwrap_or_default(),
                info.album.clone().unwrap_or_default(),
                year,
            ]),
            made: joined(&[length, codec]),
        }
    } else {
        let video = info.first(scour_tags::Kind::Video);
        Said {
            title: info.title.clone().unwrap_or_default(),
            byline: joined(&[info.artist.clone().unwrap_or_default(), year]),
            made: joined(&[
                film.filter(|&(w, h)| w > 0 && h > 0)
                    .or_else(|| video.and_then(|v| v.size))
                    .map(|(w, h)| format!("{w}×{h}"))
                    .unwrap_or_default(),
                video.map(|v| v.codec.clone()).unwrap_or_default(),
                length,
            ]),
        }
    }
}

/// A length as a player shows it: `3:07`, `1:02:45`.
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A letter as a search compares it: case and the Turkish letters' marks
/// set aside, both i's one.
fn fold(c: char) -> char {
    match c {
        'İ' | 'I' | 'ı' => 'i',
        'Ş' | 'ş' => 's',
        'Ç' | 'ç' => 'c',
        'Ğ' | 'ğ' => 'g',
        'Ö' | 'ö' => 'o',
        'Ü' | 'ü' => 'u',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Where the first of `terms` is in `line`, as a byte range.
fn first_find(line: &str, terms: &[String]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for term in terms {
        let want: Vec<char> = term.chars().map(fold).collect();
        if want.is_empty() {
            continue;
        }
        for (at, _) in line.char_indices() {
            if best.is_some_and(|(b, _)| b <= at) {
                break;
            }
            let mut chars = line[at..].char_indices();
            let mut end = at;
            let matched = want.iter().all(|w| match chars.next() {
                Some((i, c)) if fold(c) == *w => {
                    end = at + i + c.len_utf8();
                    true
                }
                _ => false,
            });
            if matched {
                best = Some((at, end));
                break;
            }
        }
    }
    best
}

fn facts_of(said: Vec<Said3>) -> ModelRc<Fact> {
    model(
        said.into_iter()
            .map(|(label, value, link)| Fact {
                label: label.into(),
                value: value.into(),
                link: link.into(),
            })
            .collect(),
    )
}

/// What was read, put on the screen.
fn show(w: &Phone, read: Read, turn: u64) {
    let p = w.global::<Peek>();
    match read {
        Read::Photo {
            picture,
            stored,
            more,
        } => {
            p.set_more(facts_of(more));
            match picture {
                Some(pic) => {
                    p.set_picture(thumbs::image(&pic));
                    p.set_shape(1);
                }
                // The small one, if the list had it, stays.
                None if p.get_shape() == 1 => {}
                None => p.set_shape(4),
            }
            with(|s| {
                if let Some(peek) = s.peek.as_mut() {
                    peek.shown = Shown::Photo;
                    peek.stored = stored;
                }
            });
        }
        Read::Film {
            still,
            said,
            size,
            more,
        } => {
            p.set_more(facts_of(more));
            if let Some((fw, fh)) = size {
                p.set_film_share(fh as f32 / fw.max(1) as f32);
            }
            let held = still.is_some();
            if let Some(still) = still {
                p.set_picture(thumbs::image(&still));
            }
            p.set_title(said.title.into());
            p.set_byline(said.byline.into());
            p.set_made(said.made.into());
            p.set_shape(5);
            let path = with(|s| {
                let peek = s.peek.as_mut()?;
                peek.shown = Shown::Film;
                peek.film = size;
                peek.held = held;
                Some(PathBuf::from(&peek.hit.path))
            })
            .flatten();
            if let Some(path) = path {
                start_player(w, path, true, turn);
            }
        }
        Read::Sound { cover, said, more } => {
            p.set_more(facts_of(more));
            p.set_picture(cover.map(|c| thumbs::image(&c)).unwrap_or_default());
            p.set_title(said.title.into());
            p.set_byline(said.byline.into());
            p.set_made(said.made.into());
            p.set_shape(6);
            let path = with(|s| {
                let peek = s.peek.as_mut()?;
                peek.shown = Shown::Sound;
                Some(PathBuf::from(&peek.hit.path))
            })
            .flatten();
            if let Some(path) = path {
                start_player(w, path, false, turn);
            }
        }
        Read::Text(lines, note) => {
            let finds: Vec<Aim> = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.find.is_some())
                .map(|(i, _)| Aim {
                    at: i,
                    share: 0.0,
                    left: 0.0,
                })
                .collect();
            let rows: Vec<TextLine> = lines.into_iter().map(text_line).collect();
            p.set_lines(model(rows));
            p.set_note(note.into());
            with(|s| {
                if let Some(peek) = s.peek.as_mut() {
                    peek.shown = Shown::Text;
                    peek.finds = finds;
                    peek.find_at = 0;
                }
            });
            p.set_shape(2);
            aim(w);
        }
        Read::Pages {
            sizes,
            n,
            finds,
            more,
        } => {
            p.set_more(facts_of(more));
            let path = with(|s| {
                let peek = s.peek.as_mut()?;
                peek.shown = Shown::Pages;
                peek.shares = sizes.iter().map(|&(w, h)| h / w.max(1.0)).collect();
                peek.drawn = vec![false; sizes.len()];
                peek.finds = finds
                    .iter()
                    .filter(|f| (f.page as usize) < sizes.len())
                    .map(|f| Aim {
                        at: f.page as usize,
                        share: f.boxes.first().map_or(0.0, |b| b[1]),
                        left: f.boxes.first().map_or(0.0, |b| b[0]),
                    })
                    .collect();
                peek.page_finds = finds;
                peek.find_at = 0;
                let rows: Vec<PageShown> = peek
                    .shares
                    .iter()
                    .enumerate()
                    .map(|(i, &share)| PageShown {
                        picture: Image::default(),
                        share,
                        marks: ModelRc::new(VecModel::from(marks_on(peek, i))),
                        ..PageShown::default()
                    })
                    .collect();
                peek.pages.set_vec(rows);
                let rail: Vec<RailPage> = (0..peek.shares.len())
                    .map(|i| RailPage {
                        picture: Image::default(),
                        found: peek.finds.iter().any(|f| f.at == i),
                    })
                    .collect();
                peek.rail.set_vec(rail);
                Some(PathBuf::from(&peek.hit.path))
            })
            .flatten();
            with(|s| {
                let words = &s.words;
                let said = if n == 1 {
                    words.get("1 page")
                } else {
                    words.with("{n} pages", &[("n", &n.to_string())])
                };
                let said = if n > PAGES_MOST {
                    format!(
                        "{said} · {}",
                        words.with(
                            "the first {n} shown; open it for the rest",
                            &[("n", &PAGES_MOST.to_string())]
                        )
                    )
                } else {
                    said
                };
                p.set_pages_said(said.into());
            });
            p.set_shape(3);
            aim(w);
            if let Some(path) = path {
                draw_rail(w, path, turn);
            }
        }
        Read::Nothing(note) => {
            p.set_note(note.into());
            p.set_shape(4);
            with(|s| {
                if let Some(peek) = s.peek.as_mut() {
                    peek.shown = Shown::Nothing;
                }
            });
        }
    }
}

fn text_line(l: Lined) -> TextLine {
    match l.find {
        Some((a, b)) => {
            let before = &l.text[..a];
            let kept = before.chars().count();
            let pre = if kept > 20 {
                let cut: String = before.chars().skip(kept - 20).collect();
                format!("…{cut}")
            } else {
                before.to_owned()
            };
            TextLine {
                no: l.no.into(),
                text: l.text.as_str().into(),
                pre: pre.into(),
                hit: l.text[a..b].into(),
                post: l.text[b..].into(),
            }
        }
        None => TextLine {
            no: l.no.into(),
            text: l.text.into(),
            ..TextLine::default()
        },
    }
}

/// The boxes of every find on page `i`, the one stepped to marked so.
fn marks_on(peek: &Peeked, i: usize) -> Vec<Mark> {
    let mut k = 0;
    let mut out = Vec::new();
    for f in &peek.page_finds {
        if (f.page as usize) < peek.shares.len() {
            if f.page as usize == i {
                for b in &f.boxes {
                    out.push(Mark {
                        l: b[0],
                        t: b[1],
                        r: b[2],
                        b: b[3],
                        now: k == peek.find_at,
                    });
                }
            }
            k += 1;
        }
    }
    out
}

/// The find stepped to brought into sight, and the count said.
fn aim(w: &Phone) {
    let Some(Some((target, k, n))) = with(|s| {
        let peek = s.peek.as_ref()?;
        let n = peek.finds.len();
        Some((peek.finds.get(peek.find_at).copied(), peek.find_at, n))
    }) else {
        return;
    };
    let p = w.global::<Peek>();
    p.set_finds_said(if n > 0 {
        format!("{} / {n}", k + 1).into()
    } else {
        "".into()
    });
    if let Some(a) = target {
        p.set_aim(a.at as i32);
        p.set_aim_top(false);
        p.set_aim_share((a.share - 0.04).max(0.0));
        p.set_aim_left((a.left - 0.04).max(0.0));
        p.set_aim_turn(p.get_aim_turn() + 1);
    }
}

/// The next find, or the previous, round from the last to the first.
pub(crate) fn find(w: &Phone, by: i32) {
    let changed = with(|s| {
        let peek = s.peek.as_mut()?;
        let n = peek.finds.len();
        if n == 0 {
            return None;
        }
        let was = peek.finds[peek.find_at].at;
        peek.find_at = (peek.find_at as i64 + i64::from(by)).rem_euclid(n as i64) as usize;
        let now = peek.finds[peek.find_at].at;
        if peek.shown == Shown::Pages {
            for page in [was, now] {
                if let Some(mut row) = peek.pages.row_data(page) {
                    row.marks = ModelRc::new(VecModel::from(marks_on(peek, page)));
                    peek.pages.set_row_data(page, row);
                }
            }
        }
        Some(())
    });
    if changed.flatten().is_some() {
        aim(w);
    }
}

/// A page from the rail brought into sight.
pub(crate) fn go_page(w: &Phone, page: i32) {
    let p = w.global::<Peek>();
    p.set_aim(page);
    p.set_aim_top(true);
    p.set_aim_share(0.0);
    p.set_aim_left(0.0);
    p.set_aim_turn(p.get_aim_turn() + 1);
}

/// The page under a third of the way down, and those in sight or a screen
/// either side of it: pages laid out a page wide, `gap` apart and from the
/// top.
fn sight(shares: &[f32], seen: &Seen) -> (usize, Vec<usize>) {
    let mut y = seen.gap;
    let mut now = 0;
    let mut near = Vec::new();
    let mark = seen.top + seen.height / 3.0;
    for (i, share) in shares.iter().enumerate() {
        let h = seen.page * share;
        if y <= mark {
            now = i;
        }
        if y + h >= seen.top - seen.height && y <= seen.top + 2.0 * seen.height {
            near.push(i);
        }
        y += h + seen.gap;
    }
    (now, near)
}

/// The stretch of each page in sight, as shares of it — left, top, right,
/// bottom — and how many pixels wide it is on a screen of `scale` pixels
/// to a length.
fn in_sight(shares: &[f32], seen: &Seen, scale: f32) -> Vec<(usize, [f32; 4], u32)> {
    let mut out = Vec::new();
    if seen.page <= 0.0 {
        return out;
    }
    let l = ((seen.left - seen.gap) / seen.page).clamp(0.0, 1.0);
    let r = ((seen.left + seen.width - seen.gap) / seen.page).clamp(0.0, 1.0);
    if r <= l {
        return out;
    }
    let mut y = seen.gap;
    for (i, share) in shares.iter().enumerate() {
        if y >= seen.top + seen.height {
            break;
        }
        let h = seen.page * share;
        if h > 0.0 && y + h > seen.top {
            let t = ((seen.top - y) / h).clamp(0.0, 1.0);
            let b = ((seen.top + seen.height - y) / h).clamp(0.0, 1.0);
            if b > t {
                let wide = ((r - l) * seen.page * scale).round().clamp(1.0, SHARP_MOST);
                out.push((i, [l, t, r, b], wide as u32));
            }
        }
        y += h + seen.gap;
    }
    out
}

/// The pages were scrolled or zoomed: the one in sight said, those near it
/// drawn, and once the view has been still a moment the stretch in sight
/// drawn again as sharp as the screen.
pub(crate) fn scrolled(w: &Phone, seen: Seen) {
    let now = with(|s| {
        let peek = s.peek.as_mut()?;
        peek.seen = seen;
        Some(sight(&peek.shares, &seen).0)
    })
    .flatten();
    if let Some(now) = now {
        w.global::<Peek>().set_page_now(now as i32);
    }
    draw_near(w);
    let settled = SETTLED.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = w.as_weak();
    slint::Timer::single_shot(SETTLE, move || {
        if SETTLED.load(Ordering::SeqCst) == settled
            && let Some(w) = weak.upgrade()
        {
            sharpen(&w, settled);
        }
    });
}

/// The stretches of the pages in sight drawn again at the screen's own
/// sharpness, when the zoom shows a page wider than it was drawn; those
/// out of sight, or all of them back at the screen's width, let go.
fn sharpen(w: &Phone, settled: u64) {
    let scale = w.window().scale_factor();
    let Some(Some((path, want))) = with(|s| {
        let peek = s.peek.as_mut()?;
        if peek.shown != Shown::Pages {
            return None;
        }
        let blurred = peek.seen.page * scale > PAGE as f32 * 1.15;
        let want = if blurred {
            in_sight(&peek.shares, &peek.seen, scale)
        } else {
            Vec::new()
        };
        for i in std::mem::take(&mut peek.sharpened) {
            if !want.iter().any(|&(j, ..)| j == i)
                && let Some(mut row) = peek.pages.row_data(i)
            {
                row.sharp = Image::default();
                peek.pages.set_row_data(i, row);
            }
        }
        peek.sharpened = want.iter().map(|&(i, ..)| i).collect();
        Some((PathBuf::from(&peek.hit.path), want))
    }) else {
        return;
    };
    if want.is_empty() {
        return;
    }
    let turn = TURN.load(Ordering::SeqCst);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let drawn: Vec<(usize, [f32; 4], Picture)> = want
            .into_iter()
            .filter_map(|(i, part, wide)| {
                Some((
                    i,
                    part,
                    scour_device::pdf_part(&path, i as u32, part, wide)?,
                ))
            })
            .collect();
        let _ = weak.upgrade_in_event_loop(move |_| {
            if TURN.load(Ordering::SeqCst) != turn || SETTLED.load(Ordering::SeqCst) != settled {
                return;
            }
            with(|s| {
                let Some(peek) = s.peek.as_ref() else { return };
                for (i, [l, t, r, b], pic) in &drawn {
                    if let Some(mut row) = peek.pages.row_data(*i) {
                        row.sharp = thumbs::image(pic);
                        row.sl = *l;
                        row.st = *t;
                        row.sr = *r;
                        row.sb = *b;
                        peek.pages.set_row_data(*i, row);
                    }
                }
            });
        });
    });
}

/// Draws the pages near the one in sight that are not drawn, two at a
/// time, and lets go of those far from it.
fn draw_near(w: &Phone) {
    let Some(Some((path, wanted))) = with(|s| {
        let peek = s.peek.as_mut()?;
        if peek.drawing || peek.shown != Shown::Pages {
            return None;
        }
        if peek.seen.page <= 0.0 {
            return None;
        }
        let (now, near) = sight(&peek.shares, &peek.seen);
        // Far pages give their memory back.
        for i in 0..peek.drawn.len() {
            if peek.drawn[i]
                && i.abs_diff(now) > KEPT
                && !near.contains(&i)
                && let Some(mut row) = peek.pages.row_data(i)
            {
                row.picture = Image::default();
                peek.pages.set_row_data(i, row);
                peek.drawn[i] = false;
            }
        }
        let wanted: Vec<u32> = near
            .into_iter()
            .filter(|&i| !peek.drawn[i])
            .take(2)
            .map(|i| i as u32)
            .collect();
        if wanted.is_empty() {
            return None;
        }
        peek.drawing = true;
        Some((PathBuf::from(&peek.hit.path), wanted))
    }) else {
        return;
    };
    let turn = TURN.load(Ordering::SeqCst);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let drawn: Vec<(u32, Option<Picture>)> = wanted
            .iter()
            .map(|&n| (n, scour_device::pdf_page(&path, n, PAGE)))
            .collect();
        let _ = weak.upgrade_in_event_loop(move |w| {
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            with(|s| {
                if let Some(peek) = s.peek.as_mut() {
                    for (n, pic) in &drawn {
                        let i = *n as usize;
                        if let Some(mut row) = peek.pages.row_data(i) {
                            row.picture = pic.as_ref().map(thumbs::image).unwrap_or_default();
                            peek.pages.set_row_data(i, row);
                        }
                        if let Some(d) = peek.drawn.get_mut(i) {
                            *d = true;
                        }
                    }
                    peek.drawing = false;
                }
            });
            draw_near(&w);
        });
    });
}

/// Every page's small picture on the rail, in turn, off the window's thread.
fn draw_rail(w: &Phone, path: PathBuf, turn: u64) {
    let n = with(|s| s.peek.as_ref().map_or(0, |p| p.shares.len())).unwrap_or(0);
    if n < 2 {
        return;
    }
    let weak = w.as_weak();
    std::thread::spawn(move || {
        for from in (0..n).step_by(6) {
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            let drawn: Vec<(usize, Picture)> = (from..(from + 6).min(n))
                .filter_map(|i| Some((i, scour_device::pdf_page(&path, i as u32, RAIL)?)))
                .collect();
            let _ = weak.upgrade_in_event_loop(move |_| {
                if TURN.load(Ordering::SeqCst) != turn {
                    return;
                }
                with(|s| {
                    if let Some(peek) = s.peek.as_ref() {
                        for (i, pic) in &drawn {
                            if let Some(mut row) = peek.rail.row_data(*i) {
                                row.picture = thumbs::image(pic);
                                peek.rail.set_row_data(*i, row);
                            }
                        }
                    }
                });
            });
        }
    });
}

/// A zoom or a drag settled on a stretch of the picture — shares, left,
/// top, right, bottom: it is drawn again as sharp as the screen shows it.
pub(crate) fn looked(w: &Phone, zoom: f32, part: [f32; 4]) {
    let look = LOOK.fetch_add(1, Ordering::SeqCst) + 1;
    let p = w.global::<Peek>();
    if zoom <= 1.01 {
        p.set_sharp(Image::default());
        return;
    }
    let Some(Some((path, Some(stored), screen))) = with(|s| {
        let peek = s.peek.as_ref()?;
        Some((PathBuf::from(&peek.hit.path), peek.stored, peek.screen))
    }) else {
        return;
    };
    let turn = TURN.load(Ordering::SeqCst);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let rect = stored.stored_rect(part);
        let long = rect[2].max(rect[3]);
        let sample = scour_device::sample_for(long, screen.0.max(screen.1));
        let pic =
            scour_device::picture_part(&path, rect, sample).map(|p| p.oriented(stored.orientation));
        let _ = weak.upgrade_in_event_loop(move |w| {
            if LOOK.load(Ordering::SeqCst) != look || TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            let Some(pic) = pic else { return };
            let p = w.global::<Peek>();
            p.set_sharp(thumbs::image(&pic));
            p.set_sharp_l(part[0]);
            p.set_sharp_t(part[1]);
            p.set_sharp_r(part[2]);
            p.set_sharp_b(part[3]);
        });
    });
}

/// The system's player opened off the window's thread: a film's frames come
/// back as pictures, the newest only, as fast as the window takes them.
fn start_player(w: &Phone, path: PathBuf, film: bool, turn: u64) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let frames: Option<scour_device::Frames> = film.then(|| {
            let slot: Arc<Mutex<Option<Picture>>> = Arc::default();
            let weak = weak.clone();
            Box::new(move |pic: Picture| {
                let empty = match slot.lock() {
                    Ok(mut s) => {
                        let empty = s.is_none();
                        *s = Some(pic);
                        empty
                    }
                    Err(_) => false,
                };
                if empty {
                    let slot = Arc::clone(&slot);
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        let pic = slot.lock().ok().and_then(|mut s| s.take());
                        let held = with(|s| s.peek.as_ref().is_some_and(|p| p.held));
                        if let Some(pic) = pic
                            && TURN.load(Ordering::SeqCst) == turn
                            && held != Some(true)
                        {
                            w.global::<Peek>().set_picture(thumbs::image(&pic));
                        }
                    });
                }
            }) as scour_device::Frames
        });
        let opened = Player::open(&path, frames, FILM_EDGE);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            match opened {
                Ok(player) => {
                    let length = player.length();
                    with(|s| {
                        if let Some(peek) = s.peek.as_mut() {
                            peek.player = Some(player);
                        }
                    });
                    let p = w.global::<Peek>();
                    p.set_player(true);
                    p.set_at_said(clock(Duration::ZERO).into());
                    p.set_length_said(clock(Duration::from_millis(length)).into());
                    tick_start(&w);
                }
                Err(e) => {
                    eprintln!("scour: the player could not open the file: {e}");
                    cannot(&w);
                }
            }
        });
    });
}

/// Said under the film that it cannot play here, with the system's player
/// a press away.
fn cannot(w: &Phone) {
    let said = with(|s| {
        (
            s.words.get("This file cannot be played here."),
            s.words.get("Open in the system player"),
        )
    });
    if let Some((note, button)) = said {
        let p = w.global::<Peek>();
        p.set_cannot_play(note.into());
        p.set_system_said(button.into());
        p.set_playing(false);
    }
}

fn tick_start(w: &Phone) {
    let timer = slint::Timer::default();
    let weak = w.as_weak();
    let mut n: u32 = 0;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            if let Some(w) = weak.upgrade() {
                tick(&w, n);
            }
            n = n.wrapping_add(1);
        },
    );
    TICK.with(|t| *t.borrow_mut() = Some(timer));
}

/// Where the player is, said; a film that stops being the app in front
/// paused; one that plays without a frame said it cannot.
fn tick(w: &Phone, n: u32) {
    let Some(Some((at, length, playing, stuck))) = with(|s| {
        let peek = s.peek.as_mut()?;
        let player = peek.player.as_ref()?;
        let at = player.position();
        let length = player.length();
        let mut playing = player.playing();
        if playing && n.is_multiple_of(4) && !scour_device::in_front() {
            player.pause();
            playing = false;
        }
        let stuck = peek.film.is_some()
            && playing
            && player.frames() == 0
            && peek.started.is_some_and(|t| t.elapsed() > NO_FRAMES);
        if stuck {
            player.pause();
        }
        Some((at, length, playing && !stuck, stuck))
    }) else {
        return;
    };
    let p = w.global::<Peek>();
    p.set_playing(playing);
    p.set_played(if length > 0 {
        (at as f32 / length as f32).clamp(0.0, 1.0)
    } else {
        0.0
    });
    p.set_at_said(clock(Duration::from_millis(at)).into());
    if stuck && p.get_cannot_play().is_empty() {
        cannot(w);
    }
}

pub(crate) fn play(w: &Phone) {
    let playing = with(|s| {
        let peek = s.peek.as_mut()?;
        let player = peek.player.as_ref()?;
        if player.playing() {
            player.pause();
            Some(false)
        } else {
            let length = player.length();
            if length > 0 && player.position() + 250 >= length {
                player.seek(0);
            }
            player.play();
            peek.held = false;
            peek.started.get_or_insert_with(Instant::now);
            Some(true)
        }
    });
    if let Some(Some(playing)) = playing {
        w.global::<Peek>().set_playing(playing);
    }
}

pub(crate) fn seek(w: &Phone, share: f32) {
    let to = with(|s| {
        let peek = s.peek.as_mut()?;
        peek.held = false;
        let player = peek.player.as_ref()?;
        let to = (player.length() as f32 * share.clamp(0.0, 1.0)) as u64;
        player.seek(to);
        Some(to)
    });
    if let Some(Some(to)) = to {
        let p = w.global::<Peek>();
        p.set_played(share);
        p.set_at_said(clock(Duration::from_millis(to)).into());
    }
}

pub(crate) fn mute(w: &Phone) {
    let p = w.global::<Peek>();
    let on = !p.get_muted();
    with(|s| {
        if let Some(player) = s.peek.as_ref().and_then(|p| p.player.as_ref()) {
            player.mute(on);
        }
    });
    p.set_muted(on);
}

/// A film the whole screen, turned on its side when it is wider than tall;
/// and back.
pub(crate) fn full_screen(w: &Phone) {
    let p = w.global::<Peek>();
    let full = !p.get_full();
    let wide = with(|s| {
        let peek = s.peek.as_ref()?;
        if let Some(player) = peek.player.as_ref() {
            player.set_edge(if full { FULL_EDGE } else { FILM_EDGE });
        }
        peek.film.map(|(fw, fh)| fw > fh)
    })
    .flatten()
    .unwrap_or(true);
    p.set_full(full);
    if wide || !full {
        scour_device::set_landscape(full && wide);
    }
}

pub(crate) fn system_player(_w: &Phone) {
    let path = with(|s| s.peek.as_ref().map(|p| PathBuf::from(&p.hit.path))).flatten();
    if let Some(path) = path {
        let _ = scour_device::open_file(&path);
    }
}

/// The callbacks of the preview this module answers.
pub(crate) fn wire(w: &Phone) {
    let p = w.global::<Peek>();
    let weak = w.as_weak();
    p.on_looked(move |z, l, t, r, b| {
        if let Some(w) = weak.upgrade() {
            looked(&w, z, [l, t, r, b]);
        }
    });
    let weak = w.as_weak();
    p.on_find(move |by| {
        if let Some(w) = weak.upgrade() {
            find(&w, by);
        }
    });
    let weak = w.as_weak();
    p.on_scrolled(move |left, top, width, height, page, gap| {
        if let Some(w) = weak.upgrade() {
            scrolled(
                &w,
                Seen {
                    left,
                    top,
                    width,
                    height,
                    page,
                    gap,
                },
            );
        }
    });
    let weak = w.as_weak();
    p.on_go_page(move |i| {
        if let Some(w) = weak.upgrade() {
            go_page(&w, i);
        }
    });
    let weak = w.as_weak();
    p.on_play(move || {
        if let Some(w) = weak.upgrade() {
            play(&w);
        }
    });
    let weak = w.as_weak();
    p.on_seek(move |share| {
        if let Some(w) = weak.upgrade() {
            seek(&w, share);
        }
    });
    let weak = w.as_weak();
    p.on_mute(move || {
        if let Some(w) = weak.upgrade() {
            mute(&w);
        }
    });
    let weak = w.as_weak();
    p.on_full_screen(move || {
        if let Some(w) = weak.upgrade() {
            full_screen(&w);
        }
    });
    let weak = w.as_weak();
    p.on_system_player(move || {
        if let Some(w) = weak.upgrade() {
            system_player(&w);
        }
    });
    p.on_fact_link(|link| {
        let _ = scour_device::open(&link);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_find_is_marked_whatever_its_case_and_marks() {
        let line = "Bu yılın GELİRLER tablosu";
        let at = first_find(line, &["gelirler".to_owned()]).expect("found");
        assert_eq!(&line[at.0..at.1], "GELİRLER");
        assert_eq!(first_find(line, &["yok".to_owned()]), None);
        // The earliest of two words is the one marked.
        let at = first_find(line, &["tablo".to_owned(), "yıl".to_owned()]).expect("found");
        assert_eq!(&line[at.0..at.1], "yıl");
    }

    #[test]
    fn a_black_frame_is_dark_and_a_title_on_black_is_not() {
        let (w, h) = (320u32, 180u32);
        let mut rgba = [16u8, 16, 16, 255].repeat((w * h) as usize);
        // A speck of noise.
        rgba[4 * 1024..4 * 1024 + 3].copy_from_slice(&[255, 255, 255]);
        let mut p = Picture {
            width: w,
            height: h,
            rgba,
        };
        assert!(dark(&p));
        // A line of white letters across the middle, three rows high.
        for y in 88..91 {
            for x in 60..260 {
                let i = 4 * (y * w + x) as usize;
                p.rgba[i..i + 3].copy_from_slice(&[230, 230, 230]);
            }
        }
        assert!(!dark(&p));
    }

    #[test]
    fn a_length_is_said_as_a_player_says_it() {
        assert_eq!(clock(Duration::from_secs(187)), "3:07");
        assert_eq!(clock(Duration::from_secs(3765)), "1:02:45");
    }

    #[test]
    fn a_name_search_marks_its_words_and_not_its_fields() {
        assert_eq!(name_words("rapor ext:pdf"), vec!["rapor".to_owned()]);
        assert_eq!(
            name_words("!taslak \"yıl sonu\""),
            vec!["yıl sonu".to_owned()]
        );
        assert!(name_words("rap*").is_empty());
        assert!(name_words("content:gelir").is_empty());
        assert_eq!(
            content_words("content:gelir rapor"),
            vec!["gelir".to_owned()]
        );
    }

    fn at(left: f32, top: f32, page: f32, gap: f32) -> Seen {
        Seen {
            left,
            top,
            width: 116.0,
            height: 120.0,
            page,
            gap,
        }
    }

    #[test]
    fn the_page_in_sight_is_the_one_a_third_of_the_way_down() {
        // Three pages, each 100 high at this width: tops at 8, 116, 224.
        let shares = [1.0, 1.0, 1.0];
        let (now, near) = sight(&shares, &at(0.0, 0.0, 100.0, 8.0));
        assert_eq!(now, 0);
        assert_eq!(near, vec![0, 1, 2]);
        let (now, _) = sight(&shares, &at(0.0, 100.0, 100.0, 8.0));
        assert_eq!(now, 1);
        // Far down a long document, the first pages are not near.
        let long = [1.0; 20];
        let (now, near) = sight(&long, &at(0.0, 1080.0, 100.0, 8.0));
        assert_eq!(now, 10);
        assert!(!near.contains(&0) && near.contains(&10));
    }

    #[test]
    fn a_zoomed_page_is_drawn_again_only_where_it_is_in_sight() {
        // Twice as wide: pages 200 by 200, 16 from the edge and apart; the
        // view 116 by 120 scrolled 66 across and 100 down sees the middle
        // half of the first page's right part and nothing of the second.
        let shares = [1.0, 1.0];
        let seen = at(66.0, 100.0, 200.0, 16.0);
        let parts = in_sight(&shares, &seen, 2.0);
        assert_eq!(parts.len(), 1);
        let (i, [l, t, r, b], wide) = parts[0];
        assert_eq!(i, 0);
        assert!(
            (l - 0.25).abs() < 1e-6 && (r - 0.83).abs() < 1e-6,
            "{l} {r}"
        );
        assert!((t - 0.42).abs() < 1e-6 && b == 1.0, "{t} {b}");
        // 0.58 of a 200-wide page on a screen of two pixels to a length.
        assert_eq!(wide, 232);
        // Further down both pages are in sight, the second from its top.
        let parts = in_sight(&shares, &at(66.0, 150.0, 200.0, 16.0), 2.0);
        assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(parts[1].1[1], 0.0);
        // Scrolled past a page's right edge, nothing of it is.
        assert!(in_sight(&shares, &at(300.0, 0.0, 200.0, 16.0), 2.0).is_empty());
    }

    #[test]
    fn dates_are_said_as_the_facts_say_them() {
        assert_eq!(exif_date("2024:05:17 14:03:22"), "2024-05-17 14:03");
        assert_eq!(exif_date("0000:00:00 00:00:00"), "");
        assert_eq!(exif_date(""), "");
        // A film's UTC, in the zone the test runs in: the same day at least.
        let said = film_date("20240517T140322.000Z");
        assert_eq!(said.len(), 16);
        assert!(said.starts_with("2024-05-1"));
        assert_eq!(film_date("garbage"), "");
    }

    #[test]
    fn a_pdfs_title_is_read_however_it_is_written() {
        assert_eq!(
            pdf_string(b"(Yillik \\(2024\\) rapor)").as_deref(),
            Some("Yillik (2024) rapor")
        );
        assert_eq!(pdf_string(b"<FEFF00C700FC>").as_deref(), Some("Çü"));
        assert_eq!(pdf_string(b"(\\376\\377\\000A)").as_deref(), Some("A"));
        assert_eq!(pdf_string(b"<<"), None);
        assert_eq!(resolution(4000, 3000), "4000 × 3000 · 12 MP");
        assert_eq!(resolution(640, 480), "640 × 480");
    }
}
