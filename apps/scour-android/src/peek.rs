//! A found file, the whole screen: the desktop's preview panel for a phone.
//! The service says what it is (`Request::Preview`, the panel's own); the
//! phone's system draws what the service cannot hand over as text — a
//! picture, a video's frame, a record's cover, a PDF's pages. The facts and
//! the three buttons are `scour_ui::preview`'s, in its order and words.

use crate::text::Words;
use crate::{Fact, Peek, Phone, TextLine, found, model, thumbs, with};
use scour_core::Hit;
use scour_device::{Media, Picture};
use scour_proto::{Request, Response};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A picture's longer side, in pixels: the phone's width.
const PICTURE: u32 = 1440;
/// A page's width, in pixels.
const PAGE: u32 = 1080;
/// Pages drawn at a time, and in all: past that, the document is opened.
const PAGES_AT_ONCE: u32 = 2;
const PAGES_MOST: u32 = 60;
/// Lines of text shown, and characters of one: a phone does not lay out a
/// minified file's single line.
const LINES: usize = 600;
const LINE_CHARS: usize = 2000;
/// Members of an archive listed.
const MEMBERS: usize = 400;

/// The file shown, and how far its pages are drawn.
pub(crate) struct Peeked {
    /// Where it is among the files found, as `State::hits` holds them.
    pub at: usize,
    pub hit: Hit,
    pub ids: [&'static str; 3],
    pages: u32,
    drawn: u32,
    drawing: bool,
    shown: Rc<VecModel<Image>>,
}

/// The file being shown: a later one drops what an earlier one still reads.
static TURN: AtomicU64 = AtomicU64::new(0);

/// What was read for the file, off the window's thread.
enum Read {
    Picture(Option<Picture>, Said),
    Text(Vec<Lined>, String),
    Pages(u32, Vec<Picture>),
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

/// Shows the file at `at` among those found, and starts reading it.
pub(crate) fn open(w: &Phone, at: usize) {
    let Some(Some((hit, terms))) = with(|s| {
        let hit = s.hits.get(at)?.clone();
        let terms = content_words(&s.query);
        fill_head(w, &hit, at, s.hits.len(), s.total, s.capped, &s.words);
        let ids = scour_ui::preview::buttons(hit.is_dir, false);
        let shown = Rc::new(VecModel::default());
        let p = w.global::<Peek>();
        p.set_pages(ModelRc::from(shown.clone()));
        p.set_buttons(model(
            ids.iter()
                .map(|id| {
                    scour_ui::preview::button(id, hit.is_dir, false)
                        .map(|i| s.words.get(i.msgid))
                        .unwrap_or_default()
                        .into()
                })
                .collect(),
        ));
        p.set_loading(s.words.get("Reading…").into());
        s.peek = Some(Peeked {
            at,
            hit: hit.clone(),
            ids,
            pages: 0,
            drawn: 0,
            drawing: false,
            shown,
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
        let read = read(&hit, &terms, &words);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if TURN.load(Ordering::SeqCst) == turn {
                show(&w, read);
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

pub(crate) fn close(w: &Phone) {
    TURN.fetch_add(1, Ordering::SeqCst);
    with(|s| s.peek = None);
    let p = w.global::<Peek>();
    p.set_picture(Image::default());
    p.set_pages(model(Vec::new()));
    p.set_lines(model(Vec::new()));
    w.set_page(0);
    w.invoke_focus_keys();
}

/// More of a document's pages, as the end of those drawn comes near.
pub(crate) fn more_pages(w: &Phone) {
    let Some(Some((path, from, to))) = with(|s| {
        let p = s.peek.as_mut()?;
        if p.drawing || p.drawn >= p.pages.min(PAGES_MOST) {
            return None;
        }
        p.drawing = true;
        let to = (p.drawn + PAGES_AT_ONCE).min(p.pages.min(PAGES_MOST));
        Some((PathBuf::from(&p.hit.path), p.drawn, to))
    }) else {
        return;
    };
    let turn = TURN.load(Ordering::SeqCst);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let drawn: Vec<Picture> = (from..to)
            .filter_map(|n| scour_device::pdf_page(&path, n, PAGE))
            .collect();
        let _ = weak.upgrade_in_event_loop(move |w| {
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            with(|s| {
                if let Some(p) = s.peek.as_mut() {
                    for d in &drawn {
                        p.shown.push(thumbs::image(d));
                    }
                    p.drawn = to;
                    p.drawing = false;
                }
            });
            pages_said(&w);
        });
    });
}

/// The header, the summary and the facts: what is known without reading.
fn fill_head(w: &Phone, hit: &Hit, at: usize, n: usize, total: u64, capped: bool, t: &Words) {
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
        label: t.get("Location").into(),
        value: folder.as_str().into(),
    }];
    lines.extend(
        facts
            .lines(mark)
            .into_iter()
            .filter(|(msgid, v)| *msgid != "Location" && !v.is_empty())
            .map(|(msgid, v)| Fact {
                label: t.get(msgid).into(),
                value: v.into(),
            }),
    );
    let rank = n - at;
    let all = format!(
        "{}{}",
        t.grouped(total.max(n as u64)),
        if capped { "+" } else { "" }
    );
    let p = w.global::<Peek>();
    p.set_name(name.into());
    p.set_where(short.into());
    p.set_place(format!("{rank} / {all}").into());
    p.set_summary(summary.join(" · ").into());
    p.set_facts(model(lines));
    p.set_has_next(at > 0);
    p.set_has_prev(at + 1 < n);
    p.set_shape(0);
    p.set_note("".into());
    p.set_title("".into());
    p.set_byline("".into());
    p.set_made("".into());
    p.set_lines(model(Vec::new()));
    p.set_picture(Image::default());
    p.set_pages_said("".into());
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

/// Reads what the file holds, off the window's thread.
fn read(hit: &Hit, terms: &[String], t: &Words) -> Read {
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
        "image" => Read::Picture(
            scour_device::picture_of(path, Media::Image, PICTURE),
            Said::default(),
        ),
        "video" => Read::Picture(
            scour_device::picture_of(path, Media::Video, PICTURE),
            tags(path, false),
        ),
        "audio" => Read::Picture(
            scour_device::picture_of(path, Media::Audio, PICTURE / 2),
            tags(path, true),
        ),
        "pdf" => match scour_device::pdf_pages(path) {
            Some(n) if n > 0 => Read::Pages(
                n,
                (0..n.min(PAGES_AT_ONCE))
                    .filter_map(|p| scour_device::pdf_page(path, p, PAGE))
                    .collect(),
            ),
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
/// picture size, codec and length. The desktop panel's lines.
fn tags(path: &Path, sound: bool) -> Said {
    let Ok(info) = scour_tags::read(path) else {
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
                video
                    .and_then(|v| v.size)
                    .map(|(w, h)| format!("{w}×{h}"))
                    .unwrap_or_default(),
                video.map(|v| v.codec.clone()).unwrap_or_default(),
                length,
            ]),
        }
    }
}

/// A length as a player shows it: `3:07`, `1:02:45`.
fn clock(d: std::time::Duration) -> String {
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

/// What was read, put on the screen.
fn show(w: &Phone, read: Read) {
    let p = w.global::<Peek>();
    match read {
        Read::Picture(picture, said) => {
            match picture {
                Some(pic) => {
                    p.set_picture(thumbs::image(&pic));
                    p.set_shape(1);
                }
                None => p.set_shape(4),
            }
            p.set_title(said.title.into());
            p.set_byline(said.byline.into());
            p.set_made(said.made.into());
        }
        Read::Text(lines, note) => {
            let rows: Vec<TextLine> = lines
                .into_iter()
                .map(|l| match l.find {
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
                })
                .collect();
            p.set_lines(model(rows));
            p.set_note(note.into());
            p.set_shape(2);
        }
        Read::Pages(n, first) => {
            let drawn = first.len() as u32;
            with(|s| {
                if let Some(peek) = s.peek.as_mut() {
                    peek.pages = n;
                    peek.drawn = drawn.max(PAGES_AT_ONCE.min(n));
                    for page in &first {
                        peek.shown.push(thumbs::image(page));
                    }
                }
            });
            p.set_shape(3);
            pages_said(w);
        }
        Read::Nothing(note) => {
            p.set_note(note.into());
            p.set_shape(4);
        }
    }
}

/// Under the pages: how many there are, and whether all are drawn.
fn pages_said(w: &Phone) {
    let Some(Some(said)) = with(|s| {
        let p = s.peek.as_ref()?;
        let words = &s.words;
        let said = if p.pages == 1 {
            words.get("1 page")
        } else {
            words.with("{n} pages", &[("n", &p.pages.to_string())])
        };
        Some(if p.pages > PAGES_MOST {
            format!(
                "{said} · {}",
                words.with(
                    "the first {n} shown; open it for the rest",
                    &[("n", &PAGES_MOST.to_string())]
                )
            )
        } else {
            said
        })
    }) else {
        return;
    };
    w.global::<Peek>().set_pages_said(said.into());
}

#[cfg(test)]
mod tests {
    use super::{clock, first_find};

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
    fn a_length_is_said_as_a_player_says_it() {
        assert_eq!(clock(std::time::Duration::from_secs(187)), "3:07");
        assert_eq!(clock(std::time::Duration::from_secs(3765)), "1:02:45");
    }
}
