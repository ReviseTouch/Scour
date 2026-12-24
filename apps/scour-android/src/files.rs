//! The file manager on the phone: the places to start from, panes and tabs,
//! choosing by holding, the work on files with its progress and its report,
//! archives walked and unpacked, and the bin with its undo. The model is
//! `scour-explorer`'s; this is the wiring to the `Explorer` global.

use crate::text::Words;
use crate::ui::{Explorer, FileRow, Phone, PlaceRow, TabChip, Tool};
use scour_explorer::{
    Bin, Binned, Bookmarks, Conflict, Desk, Entry, Opened, Pane, Place, Progress, Report, Sort,
    Weight, browsable,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Set by the notice's Stop while work runs.
static STOP: AtomicBool = AtomicBool::new(false);

/// The folders a phone keeps, offered under its own storage when they exist.
const COMMON: &[&str] = &[
    "Download",
    "Downloads",
    "DCIM",
    "Documents",
    "Pictures",
    "Movies",
    "Videos",
    "Music",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Places,
    Pane,
    Bin,
    Weigh,
}

enum Target {
    Folder(PathBuf),
    Bin,
    Access,
}

/// What a tool on the bar does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Do {
    Copy,
    Move,
    Share,
    Bin,
    More,
    Extract,
    Paste,
}

/// What an item of a sheet the file manager opened does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    NewFolder,
    Mark(bool),
    Hidden,
    SortMenu,
    SortBy(Sort),
    Reverse,
    NewTab,
    CloseTab,
    ResetTab,
    Split,
    Weigh,
    ExtractHere,
    Rename,
    Zip,
    CopyPath,
    ChooseAll,
    EmptyBin,
    Restore(usize),
    Forget(usize),
}

/// The name asked for, and what it names.
enum Asked {
    NewFolder(PathBuf),
    Rename(PathBuf),
    Zip(Vec<PathBuf>, PathBuf),
}

struct Clip {
    paths: Vec<PathBuf>,
    moving: bool,
}

pub(crate) struct Files {
    desk: Option<Desk>,
    view: View,
    marks: Bookmarks,
    bin: Option<Bin>,
    targets: Vec<Target>,
    tools: Vec<Do>,
    clip: Option<Clip>,
    undo: Vec<String>,
    notice: String,
    can_undo: bool,
    busy: bool,
    weights: (PathBuf, Vec<Weight>),
    asked: Option<Asked>,
    cache: PathBuf,
}

impl Files {
    pub fn new(home: &Path) -> Files {
        Files {
            desk: None,
            view: View::Places,
            marks: Bookmarks::load(&home.join("bookmarks"))
                .unwrap_or_else(|_| Bookmarks::empty(&home.join("bookmarks"))),
            bin: Bin::open(&scour_device::bin_home()).ok(),
            targets: Vec::new(),
            tools: Vec::new(),
            clip: None,
            undo: Vec::new(),
            notice: String::new(),
            can_undo: false,
            busy: false,
            weights: (PathBuf::new(), Vec::new()),
            asked: None,
            cache: scour_device::cache().join("opened"),
        }
    }

    fn front(&mut self) -> Option<&mut Pane> {
        self.desk.as_mut().map(Desk::front_mut)
    }

    fn say(&mut self, text: String, undo: bool) {
        self.notice = text;
        self.can_undo = undo;
    }

    /// Back: the name asked for, then the choice, then up a level. `false`
    /// when there is nothing left to go back from in the file manager.
    pub fn back(&mut self) -> bool {
        if self.asked.take().is_some() {
            return true;
        }
        if let Some(pane) = self.front().filter(|p| !p.chosen().is_empty()) {
            pane.clear_choice();
            return true;
        }
        self.up()
    }

    /// One level up; at the places, `false`: the page itself closes.
    pub fn up(&mut self) -> bool {
        match self.view {
            View::Places => false,
            View::Bin | View::Weigh => {
                self.view = if self.desk.is_some() {
                    View::Pane
                } else {
                    View::Places
                };
                true
            }
            View::Pane => {
                let roots: Vec<PathBuf> = scour_device::volumes()
                    .into_iter()
                    .map(|v| v.path)
                    .collect();
                let Some(pane) = self.front() else {
                    self.view = View::Places;
                    return true;
                };
                let at_root = matches!(pane.place(), Place::Folder(p) if roots.contains(p));
                if at_root || pane.place().up().is_none() || !matches!(pane.up(), Ok(true)) {
                    self.view = View::Places;
                }
                true
            }
        }
    }
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The colour a kind of file is drawn in, by its extension.
pub(crate) fn tint(ext: &str, dir: bool) -> slint::Brush {
    let kind = scour_core::kind_of(dir, &format!("x.{ext}"), 0);
    let token = if kind != scour_core::Kind::File {
        kind.token()
    } else if browsable(Path::new(&format!("x.{ext}"))) {
        "archive"
    } else {
        match scour_formats::of(ext)
            .and_then(|f| f.mime)
            .map(|m| m.split('/').next().unwrap_or(""))
        {
            Some("image") => "image",
            Some("video") => "video",
            Some("audio") => "audio",
            Some("text") => "code",
            _ => "doc",
        }
    };
    let c = scour_ui::kind_colour(token).unwrap_or(scour_ui::LIGHT.ink_3);
    let (a, r, g, b) = c.argb();
    slint::Brush::SolidColor(slint::Color::from_argb_u8(a, r, g, b))
}

/// A path as a person reads it: a disk's mount point given the disk's short
/// name, `Dahili/Download`, as the search's rows say it.
pub(crate) fn shown(path: &str, volumes: &[scour_device::Volume], w: &Words) -> String {
    crate::found::short(path, volumes, w)
}

fn file_row(e: &Entry, chosen: bool, w: &Words) -> FileRow {
    let mark = scour_ui::format::decimal_mark(if w.comma() { "tr" } else { "en" });
    let when = e.modified.map(scour_ui::format::stamp).unwrap_or_default();
    let detail = if e.dir {
        when
    } else if when.is_empty() {
        scour_ui::format::size(e.size, mark)
    } else {
        format!("{} · {when}", scour_ui::format::size(e.size, mark))
    };
    FileRow {
        name: e.name.as_str().into(),
        detail: detail.into(),
        dir: e.dir,
        badge: scour_ui::format::badge_of(&e.name).into(),
        tint: tint(&e.ext(), e.dir),
        chosen,
        fill: -1.0,
        ..FileRow::default()
    }
}

fn pane_rows(pane: &Pane, w: &Words) -> Vec<FileRow> {
    let chosen: Vec<&str> = pane.chosen().iter().map(|e| e.name.as_str()).collect();
    pane.entries()
        .iter()
        .map(|e| file_row(e, chosen.contains(&e.name.as_str()), w))
        .collect()
}

/// Everything the page shows, from the state.
pub(crate) fn render(win: &Phone, f: &mut Files, w: &Words) {
    let ex = win.global::<Explorer>();
    let volumes = scour_device::volumes();
    let mark = scour_ui::format::decimal_mark(if w.comma() { "tr" } else { "en" });
    ex.set_view(match f.view {
        View::Places => 0,
        View::Pane => 1,
        View::Bin => 2,
        View::Weigh => 3,
    });
    ex.set_empty_note(w.get("Empty folder").into());
    ex.set_ok_label(w.get("OK").into());
    ex.set_cancel_label(w.get("Cancel").into());
    match f.view {
        View::Places => {
            let (places, targets) = places(f, w, &volumes, mark);
            f.targets = targets;
            ex.set_title(w.get("Browse files").into());
            ex.set_path("".into());
            ex.set_places(model(places));
        }
        View::Pane => {
            if let Some(pane) = f.desk.as_ref().map(Desk::front) {
                let place = pane.place();
                let title = match place {
                    Place::Folder(p) => p
                        .file_name()
                        .map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy())
                        .into_owned(),
                    Place::Archive { file, inner } if inner.is_empty() => file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    Place::Archive { inner, .. } => {
                        inner.rsplit('/').next().unwrap_or(inner).to_owned()
                    }
                };
                let title = volumes
                    .iter()
                    .find(|v| matches!(place, Place::Folder(p) if *p == v.path))
                    .map_or(title, |v| crate::found::volume_name(v, w));
                let chosen = pane.chosen().len();
                let title = if chosen > 0 {
                    w.with("{n} selected", &[("n", &chosen.to_string())])
                } else {
                    title
                };
                ex.set_title(title.into());
                ex.set_path(shown(&place.shown(), &volumes, w).into());
                ex.set_rows(model(pane_rows(pane, w)));
            }
        }
        View::Bin => {
            ex.set_title(w.get("Bin").into());
            ex.set_path("".into());
            let items: Vec<Binned> = f
                .bin
                .as_ref()
                .map(|b| b.items().iter().rev().cloned().collect())
                .unwrap_or_default();
            ex.set_empty_note(w.get("The bin is empty").into());
            ex.set_rows(model(
                items
                    .iter()
                    .map(|b| FileRow {
                        name: b.name().into(),
                        detail: format!(
                            "{} · {}",
                            scour_ui::format::size(b.bytes, mark),
                            shown(
                                &b.from.parent().unwrap_or(&b.from).to_string_lossy(),
                                &volumes,
                                w
                            )
                        )
                        .into(),
                        dir: b.dir,
                        badge: scour_ui::format::badge_of(&b.name()).into(),
                        tint: tint(
                            &Path::new(&b.name())
                                .extension()
                                .map(|e| e.to_string_lossy().to_lowercase())
                                .unwrap_or_default(),
                            b.dir,
                        ),
                        chosen: false,
                        fill: -1.0,
                        ..FileRow::default()
                    })
                    .collect(),
            ));
        }
        View::Weigh => {
            let (at, weights) = &f.weights;
            ex.set_title(w.get("What fills this folder").into());
            ex.set_path(shown(&at.to_string_lossy(), &volumes, w).into());
            let most = weights.first().map_or(1, |x| x.bytes.max(1)) as f32;
            ex.set_rows(model(
                weights
                    .iter()
                    .map(|x| FileRow {
                        name: x.name.as_str().into(),
                        detail: format!(
                            "{} · {}",
                            scour_ui::format::size(x.bytes, mark),
                            w.with("{n} files", &[("n", &x.files.to_string())])
                        )
                        .into(),
                        dir: x.dir,
                        badge: scour_ui::format::badge_of(&x.name).into(),
                        tint: tint(
                            &Path::new(&x.name)
                                .extension()
                                .map(|e| e.to_string_lossy().to_lowercase())
                                .unwrap_or_default(),
                            x.dir,
                        ),
                        chosen: false,
                        fill: x.bytes as f32 / most,
                        ..FileRow::default()
                    })
                    .collect(),
            ));
        }
    }
    let tabs: Vec<TabChip> = f
        .desk
        .as_ref()
        .map(|d| {
            d.tabs()
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let name = match p.place() {
                        Place::Folder(dir) => dir
                            .file_name()
                            .map_or_else(|| dir.to_string_lossy(), |n| n.to_string_lossy())
                            .into_owned(),
                        Place::Archive { file, .. } => file
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    };
                    TabChip {
                        title: name.into(),
                        front: i == d.front_index(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ex.set_tabs(model(if f.view == View::Pane {
        tabs
    } else {
        Vec::new()
    }));
    let other = f.desk.as_ref().and_then(Desk::other);
    ex.set_split(other.is_some() && f.view == View::Pane);
    if let Some(o) = other {
        ex.set_other_path(shown(&o.place().shown(), &volumes, w).into());
        ex.set_other_rows(model(pane_rows(o, w)));
    }
    bar(&ex, f, w);
    ex.set_notice(f.notice.as_str().into());
    ex.set_notice_act(
        if f.busy {
            w.get("Stop")
        } else if f.can_undo {
            w.get("Undo")
        } else {
            String::new()
        }
        .into(),
    );
    if !f.busy {
        ex.set_progress(-1.0);
    }
    match &f.asked {
        Some(asked) => {
            ex.set_prompt_title(
                w.get(match asked {
                    Asked::NewFolder(_) => "Name of the new folder",
                    Asked::Rename(_) => "New name",
                    Asked::Zip(..) => "Name of the zip",
                })
                .into(),
            );
            if !ex.get_prompt() {
                let text = match asked {
                    Asked::NewFolder(_) => String::new(),
                    Asked::Rename(p) => p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    Asked::Zip(paths, dir) => {
                        let base = if paths.len() == 1 {
                            paths[0].file_stem()
                        } else {
                            dir.file_name()
                        };
                        format!(
                            "{}.zip",
                            base.map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "archive".into())
                        )
                    }
                };
                ex.set_prompt_text(text.into());
                ex.set_prompt(true);
            }
        }
        None => ex.set_prompt(false),
    }
}

fn places(
    f: &Files,
    w: &Words,
    volumes: &[scour_device::Volume],
    mark: char,
) -> (Vec<PlaceRow>, Vec<Target>) {
    let mut rows = Vec::new();
    let mut targets = Vec::new();
    if !scour_device::all_files() {
        rows.push(PlaceRow {
            title: w.get("Allow access to all files").into(),
            detail: w
                .get("Without it, only the app's own files can be seen.")
                .into(),
            kind: 4,
            fill: -1.0,
        });
        targets.push(Target::Access);
    }
    for v in volumes {
        let (detail, fill) = match scour_explorer::space(&v.path) {
            Ok(s) if s.total > 0 => (
                w.with(
                    "{free} free of {total}",
                    &[
                        ("free", &scour_ui::format::size(s.available, mark)),
                        ("total", &scour_ui::format::size(s.total, mark)),
                    ],
                ),
                s.used() as f32 / s.total as f32,
            ),
            _ => (v.path.to_string_lossy().into_owned(), -1.0),
        };
        rows.push(PlaceRow {
            title: crate::found::volume_name(v, w).into(),
            detail: detail.into(),
            kind: 0,
            fill,
        });
        targets.push(Target::Folder(v.path.clone()));
    }
    if let Some(main) = volumes.iter().find(|v| !v.removable) {
        for name in COMMON {
            let p = main.path.join(name);
            if p.is_dir() {
                rows.push(PlaceRow {
                    title: (*name).into(),
                    detail: shown(&p.to_string_lossy(), volumes, w).into(),
                    kind: 1,
                    fill: -1.0,
                });
                targets.push(Target::Folder(p));
            }
        }
    }
    for b in f.marks.items() {
        rows.push(PlaceRow {
            title: b.name.as_str().into(),
            detail: shown(&b.path.to_string_lossy(), volumes, w).into(),
            kind: 2,
            fill: -1.0,
        });
        targets.push(Target::Folder(b.path.clone()));
    }
    let (n, bytes) = f
        .bin
        .as_ref()
        .map_or((0, 0), |b| (b.items().len(), b.bytes()));
    rows.push(PlaceRow {
        title: w.get("Bin").into(),
        detail: if n == 0 {
            w.get("Empty")
        } else {
            format!(
                "{} · {}",
                w.with("{n} items", &[("n", &n.to_string())]),
                scour_ui::format::size(bytes, mark)
            )
        }
        .into(),
        kind: 3,
        fill: -1.0,
    });
    targets.push(Target::Bin);
    (rows, targets)
}

fn bar(ex: &Explorer, f: &mut Files, w: &Words) {
    let tool = |d: Do| -> Tool {
        let (label, glyph) = match d {
            Do::Copy => ("Copy", "M9 9h10v10H9zM5 15V5h10"),
            Do::Move => ("Move", "M5 12h14M13 6l6 6-6 6"),
            Do::Share => ("Share…", "M12 3v12M8 7l4-4 4 4M5 13v6h14v-6"),
            Do::Bin => ("To the bin", "M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"),
            Do::More => ("More", "M5 12h.01M12 12h.01M19 12h.01"),
            Do::Extract => ("Extract", "M12 4v11M7 10l5 5 5-5M5 20h14"),
            Do::Paste => ("Paste here", "M8 4h8v3H8zM6 6H5v14h14V6h-1"),
        };
        Tool {
            label: w.get(label).into(),
            glyph: glyph.into(),
        }
    };
    f.tools.clear();
    let mut label = String::new();
    if f.view == View::Pane && !f.busy {
        let (n, in_archive) = f
            .desk
            .as_ref()
            .map(Desk::front)
            .map_or((0, false), |p| (p.chosen().len(), !p.place().on_disk()));
        if n > 0 {
            f.tools = if in_archive {
                vec![Do::Extract]
            } else {
                vec![Do::Copy, Do::Move, Do::Share, Do::Bin, Do::More]
            };
        } else if let Some(clip) = &f.clip {
            let n = clip.paths.len().to_string();
            label = w.with(
                if clip.moving {
                    "{n} to move"
                } else {
                    "{n} to copy"
                },
                &[("n", &n)],
            );
            if !in_archive {
                f.tools = vec![Do::Paste];
            }
        }
    }
    ex.set_bar(!f.tools.is_empty());
    ex.set_bar_label(label.into());
    ex.set_tools(model(f.tools.iter().map(|&d| tool(d)).collect()));
}

/// The sheet the head's menu opens: its items, labelled, and what they do.
pub(crate) fn menu(f: &Files, w: &Words) -> Vec<(String, Act)> {
    let mut acts = Vec::new();
    match f.view {
        View::Pane => {
            let Some(desk) = f.desk.as_ref() else {
                return acts;
            };
            let pane = desk.front();
            match pane.place() {
                Place::Folder(dir) => {
                    acts.push((w.get("New folder"), Act::NewFolder));
                    let marked = f.marks.has(dir);
                    acts.push((
                        w.get(if marked {
                            "Remove from bookmarks"
                        } else {
                            "Add to bookmarks"
                        }),
                        Act::Mark(!marked),
                    ));
                    acts.push((w.get("What fills this folder"), Act::Weigh));
                }
                Place::Archive { .. } => acts.push((w.get("Extract here"), Act::ExtractHere)),
            }
            acts.push((
                w.get(if pane.show_hidden {
                    "Hide hidden files"
                } else {
                    "Show hidden files"
                }),
                Act::Hidden,
            ));
            acts.push((w.get("Sort by…"), Act::SortMenu));
            acts.push((w.get("Select all"), Act::ChooseAll));
            acts.push((w.get("New tab"), Act::NewTab));
            if desk.tabs().len() > 1 {
                acts.push((w.get("Close tab"), Act::CloseTab));
            } else {
                acts.push((w.get("Reset tab"), Act::ResetTab));
            }
            acts.push((
                w.get(if desk.other().is_some() {
                    "One pane"
                } else {
                    "Split the screen"
                }),
                Act::Split,
            ));
        }
        View::Bin | View::Places => {
            if f.bin.as_ref().is_some_and(|b| !b.items().is_empty()) {
                acts.push((w.get("Empty the bin"), Act::EmptyBin));
            }
        }
        View::Weigh => {}
    }
    acts
}

/// The sort sheet: each order, the chosen one marked, and the turn.
pub(crate) fn sort_menu(f: &Files, w: &Words) -> Vec<(String, Act)> {
    let Some(pane) = f.desk.as_ref().map(Desk::front) else {
        return Vec::new();
    };
    let mut acts: Vec<(String, Act)> = [
        (Sort::Name, "Name"),
        (Sort::Size, "Size"),
        (Sort::Modified, "Modified"),
        (Sort::Type, "Type"),
    ]
    .into_iter()
    .map(|(s, label)| {
        (
            if pane.sort == s {
                format!("• {}", w.get(label))
            } else {
                w.get(label)
            },
            Act::SortBy(s),
        )
    })
    .collect();
    acts.push((
        if pane.descending {
            format!("• {}", w.get("Reverse order"))
        } else {
            w.get("Reverse order")
        },
        Act::Reverse,
    ));
    acts
}

/// The sheet of what can be done with the chosen beyond the bar.
fn more_menu(f: &Files, w: &Words) -> Vec<(String, Act)> {
    let Some(pane) = f.desk.as_ref().map(Desk::front) else {
        return Vec::new();
    };
    let chosen = pane.chosen();
    let mut acts = Vec::new();
    if chosen.len() == 1 {
        acts.push((w.get("Rename"), Act::Rename));
        if chosen[0].dir && !f.marks.has(&chosen[0].path) {
            acts.push((w.get("Add to bookmarks"), Act::Mark(true)));
        }
    }
    acts.push((w.get("Compress to zip"), Act::Zip));
    acts.push((w.get("Copy path"), Act::CopyPath));
    acts.push((w.get("Select all"), Act::ChooseAll));
    acts
}

/// What a tap on a place does; `true` when the page changed.
pub(crate) fn place(f: &mut Files, i: usize) -> bool {
    match f.targets.get(i) {
        Some(Target::Folder(p)) => {
            let place = Place::Folder(p.clone());
            match f.desk.as_mut() {
                Some(desk) => {
                    if desk.front_mut().go(place).is_err() {
                        return false;
                    }
                }
                None => {
                    let mut pane = Pane::new(place, f.cache.clone());
                    if pane.refresh().is_err() {
                        return false;
                    }
                    f.desk = Some(Desk::new(pane));
                }
            }
            f.view = View::Pane;
            true
        }
        Some(Target::Bin) => {
            show_bin(f);
            true
        }
        Some(Target::Access) => {
            let _ = scour_device::ask_all_files();
            false
        }
        None => false,
    }
}

/// A tap on a row. Returns a sheet to open, when it opens one.
pub(crate) fn open(f: &mut Files, i: usize, w: &Words) -> Option<(String, Vec<(String, Act)>)> {
    match f.view {
        View::Pane => {
            let pane = f.front()?;
            let entry = pane.entries().get(i)?.clone();
            if !pane.chosen().is_empty() {
                pane.toggle(&entry.name);
                return None;
            }
            match pane.open(&entry) {
                Ok(Opened::Moved) => {}
                Ok(Opened::File(path)) => {
                    if let Err(e) = scour_device::open_file(&path) {
                        let why = if e.kind() == std::io::ErrorKind::NotFound {
                            w.get("The phone has not seen this file yet; tap it again in a moment.")
                        } else {
                            e.to_string()
                        };
                        f.say(w.with("Could not open: {why}", &[("why", &why)]), false);
                    }
                }
                Err(e) => f.say(
                    w.with("Could not open: {why}", &[("why", &e.to_string())]),
                    false,
                ),
            }
            None
        }
        View::Bin => {
            let items: Vec<Binned> = f.bin.as_ref()?.items().iter().rev().cloned().collect();
            let b = items.get(i)?;
            let at = f.bin.as_ref()?.items().iter().position(|x| x.id == b.id)?;
            Some((
                b.name(),
                vec![
                    (w.get("Restore"), Act::Restore(at)),
                    (w.get("Delete for good"), Act::Forget(at)),
                ],
            ))
        }
        View::Weigh => {
            let weight = f.weights.1.get(i)?.clone();
            if weight.dir {
                let dir = f.weights.0.join(&weight.name);
                f.view = View::Pane;
                let _ = f.front()?.go(Place::Folder(dir));
            }
            None
        }
        View::Places => None,
    }
}

pub(crate) fn held(f: &mut Files, i: usize) {
    if f.view != View::Pane {
        return;
    }
    if let Some(pane) = f.front()
        && let Some(name) = pane.entries().get(i).map(|e| e.name.clone())
    {
        pane.toggle(&name);
    }
}

/// A tap in the other pane brings it to the front first.
pub(crate) fn other_open(f: &mut Files, i: usize, w: &Words) {
    swap(f);
    let _ = open(f, i, w);
}

pub(crate) fn swap(f: &mut Files) {
    if let Some(desk) = f.desk.as_mut()
        && let Some(other) = desk.beside()
    {
        desk.switch(other);
    }
}

pub(crate) fn tab(f: &mut Files, i: usize) {
    if let Some(desk) = f.desk.as_mut() {
        desk.switch(i);
        let _ = desk.front_mut().refresh();
    }
}

pub(crate) fn tab_new(f: &mut Files) {
    let cache = f.cache.clone();
    if let Some(desk) = f.desk.as_mut() {
        let mut pane = Pane::new(desk.front().place().clone(), cache);
        let _ = pane.refresh();
        desk.open(pane);
    }
}

pub(crate) fn tab_close(f: &mut Files, i: usize) {
    if let Some(desk) = f.desk.as_mut()
        && desk.tabs().len() > 1
    {
        desk.close(i);
        let _ = desk.front_mut().refresh();
    }
}

pub(crate) fn tab_reset(f: &mut Files) {
    if let Some(desk) = f.desk.as_mut()
        && desk.tabs().len() == 1
    {
        let pane = desk.front_mut();
        pane.sort = Sort::Name;
        pane.descending = false;
        pane.show_hidden = false;
        pane.clear_choice();
        let _ = pane.refresh();
    }
}

pub(crate) fn cancel_bar(f: &mut Files) {
    if let Some(pane) = f.front().filter(|p| !p.chosen().is_empty()) {
        pane.clear_choice();
    } else {
        f.clip = None;
    }
}

fn chosen_paths(f: &Files) -> Vec<PathBuf> {
    f.desk
        .as_ref()
        .map(Desk::front)
        .map(|p| p.chosen().iter().map(|e| e.path.clone()).collect())
        .unwrap_or_default()
}

fn front_dir(f: &Files) -> Option<PathBuf> {
    match f.desk.as_ref()?.front().place() {
        Place::Folder(p) => Some(p.clone()),
        Place::Archive { .. } => None,
    }
}

fn other_dir(f: &Files) -> Option<PathBuf> {
    match f.desk.as_ref()?.other()?.place() {
        Place::Folder(p) => Some(p.clone()),
        Place::Archive { .. } => None,
    }
}

/// A tool on the bar. Returns a sheet to open, when it opens one.
pub(crate) fn tool(
    win: &Phone,
    f: &mut Files,
    i: usize,
    w: &Words,
) -> Option<(String, Vec<(String, Act)>)> {
    let d = *f.tools.get(i)?;
    match d {
        Do::Copy | Do::Move => {
            let paths = chosen_paths(f);
            f.front()?.clear_choice();
            let moving = d == Do::Move;
            match other_dir(f) {
                Some(into) => transfer(win, f, paths, into, moving, w),
                None => f.clip = Some(Clip { paths, moving }),
            }
        }
        Do::Paste => {
            let clip = f.clip.take()?;
            let into = front_dir(f)?;
            transfer(win, f, clip.paths, into, clip.moving, w);
        }
        Do::Share => {
            let paths = chosen_paths(f);
            match scour_device::share(&paths) {
                Ok(()) => f.front()?.clear_choice(),
                Err(e) => {
                    let why = if e.kind() == std::io::ErrorKind::NotFound {
                        w.get("The phone has not seen this file yet; tap it again in a moment.")
                    } else {
                        e.to_string()
                    };
                    f.say(w.with("Could not open: {why}", &[("why", &why)]), false);
                }
            }
        }
        Do::Bin => {
            let paths = chosen_paths(f);
            f.front()?.clear_choice();
            to_bin(f, &paths, w);
        }
        Do::More => {
            return Some((
                w.with("{n} selected", &[("n", &chosen_paths(f).len().to_string())]),
                more_menu(f, w),
            ));
        }
        Do::Extract => extract_chosen(win, f, w),
    }
    None
}

pub(crate) fn to_bin(f: &mut Files, paths: &[PathBuf], w: &Words) {
    let Some(bin) = f.bin.as_mut() else {
        f.say(w.get("The bin cannot be opened."), false);
        return;
    };
    let mut ids = Vec::new();
    let mut failed = 0;
    for p in paths {
        match bin.put(p) {
            Ok(b) => ids.push(b.id),
            Err(_) => failed += 1,
        }
    }
    scour_device::scanned(paths);
    let mut text = w.with("{n} moved to the bin", &[("n", &ids.len().to_string())]);
    if failed > 0 {
        text = format!(
            "{text} · {}",
            w.with("{n} failed", &[("n", &failed.to_string())])
        );
    }
    f.undo = ids;
    f.say(text, !f.undo.is_empty());
    refresh(f);
}

/// The notice's button: Stop while work runs, Undo after binning.
pub(crate) fn notice_tapped(f: &mut Files, w: &Words) {
    if f.busy {
        STOP.store(true, Ordering::SeqCst);
        return;
    }
    if !f.can_undo {
        return;
    }
    let ids = std::mem::take(&mut f.undo);
    let mut back = Vec::new();
    if let Some(bin) = f.bin.as_mut() {
        for id in &ids {
            if let Ok(p) = bin.restore(id) {
                back.push(p);
            }
        }
    }
    scour_device::scanned(&back);
    f.say(
        w.with("{n} restored", &[("n", &back.len().to_string())]),
        false,
    );
    refresh(f);
}

/// A sheet's item, for the file manager.
pub(crate) fn act(
    win: &Phone,
    f: &mut Files,
    act: Act,
    w: &Words,
) -> Option<(String, Vec<(String, Act)>)> {
    match act {
        Act::NewFolder => f.asked = Some(Asked::NewFolder(front_dir(f)?)),
        Act::Mark(add) => {
            let target = match chosen_paths(f).as_slice() {
                [one] if add => one.clone(),
                _ => front_dir(f)?,
            };
            let _ = if add {
                f.marks.add(&target)
            } else {
                f.marks.remove(&target)
            };
            f.front()?.clear_choice();
        }
        Act::Hidden => {
            let pane = f.front()?;
            pane.show_hidden = !pane.show_hidden;
            let _ = pane.refresh();
        }
        Act::SortMenu => return Some((w.get("Sort by…"), sort_menu(f, w))),
        Act::SortBy(s) => {
            let pane = f.front()?;
            pane.sort = s;
            let _ = pane.refresh();
        }
        Act::Reverse => {
            let pane = f.front()?;
            pane.descending = !pane.descending;
            let _ = pane.refresh();
        }
        Act::NewTab => {
            tab_new(f);
        }
        Act::CloseTab => {
            let at = f.desk.as_ref()?.front_index();
            tab_close(f, at);
        }
        Act::ResetTab => {
            tab_reset(f);
        }
        Act::Split => split(f)?,
        Act::Weigh => weigh(win, f, front_dir(f)?, w),
        Act::ExtractHere => {
            let Place::Archive { file, .. } = f.desk.as_ref()?.front().place().clone() else {
                return None;
            };
            extract_all(win, f, file, w);
        }
        Act::Rename => f.asked = Some(Asked::Rename(chosen_paths(f).into_iter().next()?)),
        Act::Zip => {
            let paths = chosen_paths(f);
            f.asked = Some(Asked::Zip(paths, front_dir(f)?));
        }
        Act::CopyPath => {
            let paths: Vec<String> = chosen_paths(f)
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let _ = scour_device::copy(&paths.join("\n"));
            f.front()?.clear_choice();
        }
        Act::ChooseAll => f.front()?.choose_all(),
        Act::EmptyBin => {
            let n = f.bin.as_mut()?.empty(i64::MAX).unwrap_or(0);
            f.say(
                w.with("{n} deleted for good", &[("n", &n.to_string())]),
                false,
            );
        }
        Act::Restore(at) => {
            let id = f.bin.as_ref()?.items().get(at)?.id.clone();
            if let Ok(p) = f.bin.as_mut()?.restore(&id) {
                scour_device::scanned(&[p]);
                f.say(w.with("{n} restored", &[("n", "1")]), false);
            }
        }
        Act::Forget(at) => {
            let id = f.bin.as_ref()?.items().get(at)?.id.clone();
            let _ = f.bin.as_mut()?.remove(&id);
            f.say(w.with("{n} deleted for good", &[("n", "1")]), false);
        }
    }
    None
}

/// The name typed into the prompt.
pub(crate) fn named(win: &Phone, f: &mut Files, name: &str, w: &Words) {
    let Some(asked) = f.asked.take() else { return };
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    match asked {
        Asked::NewFolder(dir) => match scour_explorer::new_folder(&dir, name) {
            Ok(_) => refresh(f),
            Err(e) => f.say(
                w.with("Could not do it: {why}", &[("why", &e.to_string())]),
                false,
            ),
        },
        Asked::Rename(path) => match scour_explorer::rename(&path, name) {
            Ok(to) => {
                scour_device::scanned(&[path, to]);
                refresh(f);
            }
            Err(e) => f.say(
                w.with("Could not do it: {why}", &[("why", &e.to_string())]),
                false,
            ),
        },
        Asked::Zip(paths, dir) => {
            let name = if name.to_lowercase().ends_with(".zip") {
                name.to_owned()
            } else {
                format!("{name}.zip")
            };
            let to = dir.join(name);
            if to.exists() {
                f.say(
                    w.with(
                        "Could not do it: {why}",
                        &[("why", &w.get("the name is taken"))],
                    ),
                    false,
                );
                return;
            }
            if let Some(pane) = f.front() {
                pane.clear_choice();
            }
            let total = paths.iter().map(|p| tally(p)).sum::<u64>().max(1);
            run(win, f, w.get("Compressing…"), move |tick| {
                let mut done = 0u64;
                let made = scour_archive::make_zip(&paths, &to, &mut |_| {
                    done += 1;
                    tick(done as f32 / total as f32)
                });
                Outcome {
                    changed: vec![to.clone()],
                    said: made
                        .map(|n| {
                            (
                                Said::Zipped(
                                    to.file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default(),
                                    n,
                                ),
                                None,
                            )
                        })
                        .unwrap_or_else(|e| (Said::Failed(e.to_string()), None)),
                }
            });
        }
    }
}

/// Files under `path`, for the share a zip's progress is counted against.
fn tally(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .map(|it| it.flatten().map(|e| tally(&e.path())).sum())
            .unwrap_or(0),
        Ok(_) => 1,
        Err(_) => 0,
    }
}

/// What work said when it ended, put in words on the UI thread.
enum Said {
    Report(Report, bool),
    Extracted(u64),
    Zipped(String, u64),
    Weighed,
    Failed(String),
}

struct Outcome {
    changed: Vec<PathBuf>,
    said: (Said, Option<(PathBuf, Vec<Weight>)>),
}

/// Runs `job` on a thread of its own, the notice showing `label` and the
/// progress `job` reports, Stop asking it to end. When it ends, what changed
/// is told to MediaStore and the panes read again.
fn run(
    win: &Phone,
    f: &mut Files,
    label: String,
    job: impl FnOnce(&mut dyn FnMut(f32) -> bool) -> Outcome + Send + 'static,
) {
    if f.busy {
        return;
    }
    f.busy = true;
    STOP.store(false, Ordering::SeqCst);
    f.say(label, false);
    win.global::<Explorer>().set_progress(0.0);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let mut last = Instant::now();
        let tick_weak = weak.clone();
        let mut tick = move |share: f32| {
            if last.elapsed() > Duration::from_millis(100) {
                last = Instant::now();
                let _ = tick_weak
                    .upgrade_in_event_loop(move |w| w.global::<Explorer>().set_progress(share));
            }
            !STOP.load(Ordering::SeqCst)
        };
        let out = job(&mut tick);
        let _ = weak.upgrade_in_event_loop(move |win| {
            scour_device::scanned(&out.changed);
            crate::with(|s| {
                let f = &mut s.files;
                f.busy = false;
                let (said, weights) = out.said;
                if let Some(weights) = weights {
                    f.weights = weights;
                    f.view = View::Weigh;
                }
                let text = words_for(said, &s.words);
                f.say(text, false);
                refresh(f);
                render(&win, f, &s.words);
            });
        });
    });
}

fn words_for(said: Said, w: &Words) -> String {
    match said {
        Said::Report(r, moving) => {
            let mut parts = vec![w.with(
                if moving { "{n} moved" } else { "{n} copied" },
                &[("n", &(r.files).to_string())],
            )];
            if !r.skipped.is_empty() {
                parts.push(w.with("{n} skipped", &[("n", &r.skipped.len().to_string())]));
            }
            if !r.failed.is_empty() {
                parts.push(w.with("{n} failed", &[("n", &r.failed.len().to_string())]));
            }
            if r.stopped {
                parts.push(w.get("stopped"));
            }
            parts.join(" · ")
        }
        Said::Extracted(n) => w.with("{n} extracted", &[("n", &n.to_string())]),
        Said::Zipped(name, n) => w.with(
            "{name}: {n} files packed",
            &[("name", &name), ("n", &n.to_string())],
        ),
        Said::Weighed => String::new(),
        Said::Failed(why) => w.with("Could not do it: {why}", &[("why", &why)]),
    }
}

fn transfer(
    win: &Phone,
    f: &mut Files,
    paths: Vec<PathBuf>,
    into: PathBuf,
    moving: bool,
    w: &Words,
) {
    let label = w.get(if moving { "Moving…" } else { "Copying…" });
    run(win, f, label, move |tick| {
        let mut go_on = |p: &Progress| {
            tick(if p.total_bytes > 0 {
                p.bytes as f32 / p.total_bytes as f32
            } else {
                0.0
            })
        };
        let report = if moving {
            scour_explorer::move_to(&paths, &into, Conflict::KeepBoth, &mut go_on)
        } else {
            scour_explorer::copy(&paths, &into, Conflict::KeepBoth, &mut go_on)
        };
        let mut changed: Vec<PathBuf> = paths
            .iter()
            .filter_map(|p| p.file_name().map(|n| into.join(n)))
            .collect();
        if moving {
            changed.extend(paths.iter().cloned());
        }
        match report {
            Ok(r) => Outcome {
                changed,
                said: (Said::Report(r, moving), None),
            },
            Err(e) => Outcome {
                changed,
                said: (Said::Failed(e.to_string()), None),
            },
        }
    });
}

/// The chosen members of an archive, written beside it: files as they are,
/// a folder with all it holds.
fn extract_chosen(win: &Phone, f: &mut Files, w: &Words) {
    let Some(pane) = f.desk.as_ref().map(Desk::front) else {
        return;
    };
    let Place::Archive { file, .. } = pane.place().clone() else {
        return;
    };
    let wanted: Vec<(String, bool)> = pane
        .chosen()
        .iter()
        .filter_map(|e| e.inner.clone().map(|i| (i, e.dir)))
        .collect();
    let into = file.parent().map(Path::to_path_buf).unwrap_or_default();
    if let Some(pane) = f.front() {
        pane.clear_choice();
    }
    run(win, f, w.get("Extracting…"), move |tick| {
        let members = match scour_archive::list(&file) {
            Ok(m) => m,
            Err(e) => {
                return Outcome {
                    changed: Vec::new(),
                    said: (Said::Failed(e.to_string()), None),
                };
            }
        };
        let picked: Vec<&scour_archive::Member> = members
            .iter()
            .filter(|m| !m.dir)
            .filter(|m| {
                wanted.iter().any(|(inner, dir)| {
                    if *dir {
                        m.path.starts_with(&format!("{inner}/"))
                    } else {
                        &m.path == inner
                    }
                })
            })
            .collect();
        let mut done = 0u64;
        let mut changed = Vec::new();
        for (k, m) in picked.iter().enumerate() {
            if !tick(k as f32 / picked.len().max(1) as f32) {
                break;
            }
            // Kept under the chosen member's own folder, as it was inside.
            let base = wanted.iter().find(|(inner, dir)| {
                *dir && m.path.starts_with(&format!("{inner}/")) || !*dir && &m.path == inner
            });
            let rel = match base {
                Some((inner, true)) => {
                    let top = inner.rsplit('/').next().unwrap_or(inner);
                    format!("{top}/{}", &m.path[inner.len() + 1..])
                }
                _ => m.name().to_owned(),
            };
            let mut to = into.join(&rel);
            if to.exists() {
                to = free(&to);
            }
            if let Some(dir) = to.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if scour_archive::extract_one(&file, &m.path, &to).is_ok() {
                done += 1;
                changed.push(to);
            }
        }
        Outcome {
            changed,
            said: (Said::Extracted(done), None),
        }
    });
}

/// The whole archive into a folder beside it named after it.
fn extract_all(win: &Phone, f: &mut Files, file: PathBuf, w: &Words) {
    let stem = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = [
        "tar.gz", "tar.bz2", "tar.xz", "tar.zst", "tgz", "zip", "7z", "rar", "tar", "gz", "bz2",
        "xz", "zst", "jar", "cbz",
    ]
    .iter()
    .find_map(|e| {
        stem.to_lowercase()
            .strip_suffix(&format!(".{e}"))
            .map(|s| stem[..s.len()].to_owned())
    })
    .unwrap_or(stem);
    let mut into = file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join(stem);
    if into.exists() {
        into = free(&into);
    }
    run(win, f, w.get("Extracting…"), move |tick| {
        let total = scour_archive::list(&file)
            .map(|m| m.len())
            .unwrap_or(1)
            .max(1) as f32;
        let mut k = 0f32;
        let done = scour_archive::extract_all(&file, &into, &mut |_| {
            k += 1.0;
            tick(k / total)
        });
        match done {
            Ok(u) => Outcome {
                changed: vec![into.clone()],
                said: (Said::Extracted(u.files), None),
            },
            Err(e) => Outcome {
                changed: vec![into.clone()],
                said: (Said::Failed(e.to_string()), None),
            },
        }
    });
}

fn weigh(win: &Phone, f: &mut Files, dir: PathBuf, w: &Words) {
    run(win, f, w.get("Weighing…"), move |tick| {
        let mut seen = 0f32;
        match scour_explorer::weigh(&dir, &mut |n| {
            seen = n as f32;
            tick((seen / 100_000.0).min(0.95))
        }) {
            Ok((weights, _)) => Outcome {
                changed: Vec::new(),
                said: (Said::Weighed, Some((dir.clone(), weights))),
            },
            Err(e) => Outcome {
                changed: Vec::new(),
                said: (Said::Failed(e.to_string()), None),
            },
        }
    });
}

/// The first of `name (2).ext`, `name (3).ext`, … that is free.
fn free(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// The last notice cleared, unless work is running under it.
pub(crate) fn quiet(f: &mut Files) {
    if !f.busy {
        f.say(String::new(), false);
    }
}

/// The name asked for, not given.
pub(crate) fn unasked(f: &mut Files) {
    f.asked = None;
}

/// The panes read again: after work, after a sheet's item.
pub(crate) fn refresh(f: &mut Files) {
    if let Some(desk) = f.desk.as_mut() {
        let _ = desk.front_mut().refresh();
        if let Some(o) = desk.other_mut() {
            let _ = o.refresh();
        }
    }
}

/// A found file's new name asked for, over its folder: the search's menu
/// renames where the file manager does.
pub(crate) fn rename_at(f: &mut Files, path: &Path) {
    if let Some(dir) = path.parent() {
        open_at(f, dir);
    }
    f.asked = Some(Asked::Rename(path.to_path_buf()));
}

/// `SCOUR_PHONE_FILES`: the page opened at a folder, for the snapshot.
pub(crate) fn open_at(f: &mut Files, dir: &Path) {
    let raw = dir.to_string_lossy();
    let place = if let Some((arch, inner)) = scour_core::path::split_archive_member(&raw) {
        Place::Archive {
            file: PathBuf::from(arch),
            inner: inner.trim_end_matches('/').to_owned(),
        }
    } else if dir.is_file() {
        Place::Archive {
            file: dir.to_path_buf(),
            inner: String::new(),
        }
    } else {
        Place::Folder(dir.to_path_buf())
    };
    let mut pane = Pane::new(place, f.cache.clone());
    if pane.refresh().is_ok() {
        f.desk = Some(Desk::new(pane));
        f.view = View::Pane;
    }
}

pub(crate) fn show_bin(f: &mut Files) {
    f.view = View::Bin;
}

/// Two panes, or one again. The second is another tab when there is one,
/// else a new tab at the same folder.
pub(crate) fn split(f: &mut Files) -> Option<()> {
    let desk = f.desk.as_mut()?;
    if desk.other().is_some() {
        desk.split(None);
        return Some(());
    }
    let front = desk.front_index();
    let other = match (0..desk.tabs().len()).find(|&t| t != front) {
        Some(t) => t,
        None => {
            let mut pane = Pane::new(desk.front().place().clone(), f.cache.clone());
            let _ = pane.refresh();
            let new = desk.open(pane);
            desk.switch(front);
            new
        }
    };
    desk.split(Some(other));
    let _ = desk.other_mut()?.refresh();
    Some(())
}
