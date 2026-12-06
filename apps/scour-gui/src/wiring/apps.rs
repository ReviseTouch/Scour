//! The applications above the files: the system's list read once, off this
//! thread; laid out by `scour_ui::apps` on every query; started from here.
//! Under `app:` they are all the window shows, the program files the index
//! holds among them, asked for off this thread too. A program file that has
//! not run before, or has changed since, is asked about first.

use super::*;
use crate::ui::AppLine;
use scour_apps::{App, Freshness, From, Runs};
use scour_ui::apps::{ABOVE, Ask, Named, ONLY, ask, ask_with, order};

#[derive(Default)]
struct Held {
    installed: Vec<App>,
    /// When `installed` was read; `None` while a reading is under way.
    read: Option<Freshness>,
    /// The query the lines were laid out for.
    query: String,
    shown: Vec<App>,
    /// A program file waiting on its question.
    asked: Option<App>,
    cat: Option<Rc<RefCell<Rc<Catalogue>>>>,
    /// The service, for the program files `app:` names.
    service: Option<std::sync::Arc<scour_client::Pool>>,
    /// Those files, and the query they were found for. The last answer stays
    /// shown until the next lands: the words narrow it meanwhile.
    found: Vec<std::path::PathBuf>,
    found_for: String,
    /// Pictures by the name their entry gives: `app:` alone draws a few
    /// hundred, each a theme lookup and a decode, at every keystroke.
    icons: std::collections::HashMap<String, (slint::Image, bool)>,
}

thread_local! {
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

/// Where the starts are counted: beside the index, per person.
fn runs_at() -> std::path::PathBuf {
    scour_config::runs_path()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(crate) fn wire(wiring: &Wiring) {
    let Wiring {
        window, cat, addr, ..
    } = *wiring;
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        h.cat = Some(Rc::clone(cat));
        h.service = Some(std::sync::Arc::new(scour_client::Pool::new(
            addr.as_str(),
            1,
        )));
    });
    read(window);

    let weak = window.as_weak();
    window.on_app_start(move |i, reveal| {
        let Some(w) = weak.upgrade() else { return };
        let Some(app) = HELD.with(|h| h.borrow().shown.get(i as usize).cloned()) else {
            return;
        };
        if reveal {
            scour_openers::reveal(&[app.path.as_path()]);
            return;
        }
        run(&w, app);
    });
}

/// **Read off this thread**: a few hundred entry files, and on Windows the
/// shell's list, which takes its time. Laid out again when it lands.
fn read(w: &MainWindow) {
    HELD.with(|h| h.borrow_mut().read = None);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let fresh = Freshness::now();
        let began = std::time::Instant::now();
        let apps = scour_apps::installed();
        let took = began.elapsed();
        let _ = slint::invoke_from_event_loop(move || {
            trace(&format!("apps: {} read in {took:?}", apps.len()));
            HELD.with(|h| {
                let mut h = h.borrow_mut();
                h.installed = apps;
                h.read = Some(fresh);
            });
            if let Some(w) = weak.upgrade() {
                show(&w);
            }
        });
    });
}

/// The query changed: the applications it names, laid out again — and the
/// system's list read again first when something was installed meanwhile.
pub(crate) fn follow(w: &MainWindow, query: &str) {
    let stale = HELD.with(|h| {
        let mut h = h.borrow_mut();
        h.query = query.to_owned();
        h.read.as_ref().is_some_and(Freshness::stale)
    });
    let asked = ask(query);
    if stale && !matches!(asked, Ask::No) {
        read(w);
    }
    if matches!(asked, Ask::Only(_)) {
        seek(w, query);
    } else {
        HELD.with(|h| {
            let mut h = h.borrow_mut();
            h.found.clear();
            h.found_for.clear();
        });
    }
    show(w);
}

/// **Off this thread**: the program files the query names, from the index.
/// An answer for a query since replaced is dropped.
fn seek(w: &MainWindow, query: &str) {
    let Some(service) = HELD.with(|h| h.borrow().service.clone()) else {
        return;
    };
    let weak = w.as_weak();
    let query = query.to_owned();
    std::thread::spawn(move || {
        let paths = service
            .call(scour_client::programs(query.clone()))
            .map(scour_client::program_paths)
            .unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let current = HELD.with(|h| {
                let mut h = h.borrow_mut();
                if h.query != query {
                    return false;
                }
                h.found = paths;
                h.found_for = query;
                true
            });
            if current && let Some(w) = weak.upgrade() {
                show(&w);
            }
        });
    });
}

fn show(w: &MainWindow) {
    let (lines, only): (Vec<AppLine>, bool) = HELD.with(|h| {
        let mut h = h.borrow_mut();
        let (words, limit, only) = match ask_with(&h.query, w.get_apps_above()) {
            Ask::No => {
                h.shown.clear();
                return (Vec::new(), false);
            }
            Ask::Above(words) => (words, ABOVE, false),
            Ask::Only(words) => (words, ONLY, true),
        };
        let runs = Runs::open(&runs_at());
        // Program files started before stand with the system's own; under
        // `app:` so do the ones the index holds.
        let ran = runs
            .iter()
            .map(|(id, _)| std::path::PathBuf::from(id))
            .filter(|p| p.is_absolute());
        let found = if only { h.found.clone() } else { Vec::new() };
        let files = scour_apps::program_files(&h.installed, ran.chain(found));
        let pool: Vec<&App> = h.installed.iter().chain(files.iter()).collect();
        let named: Vec<Named> = pool
            .iter()
            .map(|a| {
                let r = runs.get(&a.id).unwrap_or_default();
                Named {
                    name: &a.name,
                    also: &a.also,
                    count: r.count,
                    last: r.last,
                }
            })
            .collect();
        let picked: Vec<App> = order(&words, &named, now(), limit)
            .into_iter()
            .map(|i| pool[i].clone())
            .collect();
        let cat = h.cat.as_ref().map(|c| c.borrow().clone());
        let lines = picked
            .iter()
            .map(|a| {
                let (icon, iconed) = h
                    .icons
                    .entry(a.icon.clone())
                    .or_insert_with(|| icon_of(a))
                    .clone();
                AppLine {
                    name: a.name.as_str().into(),
                    about: cat.as_ref().map(|c| about(a, c)).unwrap_or_default().into(),
                    place: a.place().to_string_lossy().as_ref().into(),
                    icon,
                    iconed,
                }
            })
            .collect();
        h.shown = picked;
        (lines, only)
    });
    let any = !lines.is_empty();
    w.set_apps_only(only);
    if let Some(cat) = HELD.with(|h| h.borrow().cat.as_ref().map(|c| c.borrow().clone())) {
        w.set_apps_none(t(&cat, "No application or program file by this name"));
    }
    w.set_apps(slint::ModelRc::new(slint::VecModel::from(lines)));
    if any {
        w.set_selected(-1);
        w.set_app_sel(0);
    } else if w.get_app_sel() >= 0 {
        w.set_app_sel(-1);
        if w.get_rows().row_count() > 0 {
            w.set_selected(0);
        }
    }
}

/// What it is, and where it came from when that is not the system. Where it
/// lives is its own column.
fn about(app: &App, cat: &Catalogue) -> String {
    scour_ui::apps::about(
        &app.generic,
        &t(cat, app.from.msgid()),
        app.from == From::Installed,
        None,
    )
}

/// The icon its entry names, from the theme or from the file it points at.
fn icon_of(app: &App) -> (slint::Image, bool) {
    use scour_thumbs::sysicon::{SystemIcon, lookup};
    let image = if app.icon.starts_with('/') {
        slint::Image::load_from_path(std::path::Path::new(&app.icon)).ok()
    } else if !app.icon.is_empty() {
        lookup(&format!("app:{}", app.icon), 64).and_then(|ic| match ic {
            SystemIcon::Svg(bytes) => slint::Image::load_from_svg_data(&bytes).ok(),
            SystemIcon::Png(bytes) => {
                image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                    .ok()
                    .map(|i| i.into_rgba8())
                    .filter(|i| i.width() > 0 && i.height() > 0)
                    .map(|i| {
                        slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                            i.as_raw(),
                            i.width(),
                            i.height(),
                        ))
                    })
            }
            SystemIcon::Rgba {
                width,
                height,
                rgba,
            } => (width > 0 && height > 0 && rgba.len() == width as usize * height as usize * 4)
                .then(|| {
                    slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &rgba, width, height,
                    ))
                }),
        })
    } else {
        None
    };
    match image {
        Some(i) => (i, true),
        None => (slint::Image::default(), false),
    }
}

/// Start it, or ask first when it is a program file not trusted yet.
pub(crate) fn run(w: &MainWindow, app: App) {
    let Some(cat) = HELD.with(|h| h.borrow().cat.as_ref().map(|c| c.borrow().clone())) else {
        return;
    };
    if app.from == From::Portable && !Runs::open(&runs_at()).trusted(&app.path) {
        w.set_ask_title(t(&cat, "Run {name}?").replace("{name}", &app.name).into());
        w.set_ask_body(
            format!(
                "{}\n{}",
                t(&cat, "This file is a program. Opening it starts it."),
                app.path.display()
            )
            .into(),
        );
        w.set_ask_yes(t(&cat, "Run"));
        w.set_ask_no(t(&cat, "Cancel"));
        w.set_ask_typing(false);
        HELD.with(|h| h.borrow_mut().asked = Some(app));
        w.set_ask_open(true);
        return;
    }
    start(w, &app, &cat);
}

/// The question about a program file answered. False when the question was
/// somebody else's.
pub(crate) fn answered(w: &MainWindow, yes: bool) -> bool {
    let Some(app) = HELD.with(|h| h.borrow_mut().asked.take()) else {
        return false;
    };
    if yes && let Some(cat) = HELD.with(|h| h.borrow().cat.as_ref().map(|c| c.borrow().clone())) {
        start(w, &app, &cat);
    }
    true
}

fn start(w: &MainWindow, app: &App, cat: &Catalogue) {
    match scour_apps::start(app) {
        Ok(()) => {
            let file = (app.from == From::Portable)
                .then(|| scour_apps::stamp(&app.path))
                .flatten();
            if let Err(e) = Runs::open(&runs_at()).record(&app.id, file, now()) {
                trace(&format!("apps: the start was not counted: {e}"));
            }
            told(
                w,
                t(cat, "Started {name}").replace("{name}", &app.name).into(),
            );
        }
        Err(e) => told(
            w,
            t(cat, "could not start {name}: {why}")
                .replace("{name}", &app.name)
                .replace("{why}", &e.to_string())
                .into(),
        ),
    }
}
