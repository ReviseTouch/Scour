//! Scour on a phone: a launcher's search. Applications from the first letter
//! in a strip above the query, every one under `app:`, a sum worked out, and
//! the words to the web when little else matched. Files come next, through
//! the service, as every face asks it.
//!
//! The same code runs as `scour-phone` on the desktop, a window the size of a
//! phone; `SCOUR_PHONE_SNAP` draws it into a file instead (`snap.rs`).

/// The interface, as `slint-build` generated it, wrapped in a module so the
/// workspace's lints stop at the generated boundary.
mod ui {
    #![allow(
        missing_debug_implementations,
        clippy::all,
        clippy::pedantic,
        unused_qualifications
    )]
    slint::include_modules!();
}

use ui::{
    AppCell, AppRow, Capsule, ChipRow, Choice, Explorer, FileRow, Line, Phone, Scheme, Theme,
};

mod apps;
mod capsules;
mod files;
mod found;
mod service;
mod settings;
#[cfg(not(target_os = "android"))]
mod snap;
mod text;
mod theme;
mod web;

use apps::Apps;
use scour_core::Hit;
use settings::Settings;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use text::Words;
use web::{Does, Row};

/// How many suggestions stand above the web's row.
const SUGGESTIONS: usize = 4;
/// Typed letters wait this long before suggestions are asked for: a word
/// typed quickly is asked once.
const SETTLE: Duration = Duration::from_millis(250);
/// The list of applications is read again on a query begun this long after
/// the last reading: what was installed or removed meanwhile shows.
const STALE: Duration = Duration::from_secs(10);
/// A Back this soon after one that closed something is that one again:
/// Android 16 sends the key down the queue and calls the activity's back
/// callback as well, which Slint hands on as a key of its own.
const TWICE: Duration = Duration::from_millis(200);
/// While the service reads files for a `content:` term, what it found is
/// asked for this often…
const AGAIN: Duration = Duration::from_millis(400);
/// …for this long: the service itself reads for 15 s nobody has asked for.
const READING: Duration = Duration::from_secs(20);
/// Extension chips to a row of their sheet.
const CHIPS: usize = 4;

/// What an item of the open sheet does.
enum Sheet {
    AppInfo,
    Uninstall,
    File(files::Act),
    /// What a found file's sheet does, and to which.
    Found(Hit, usize),
    /// Every extension out of the query.
    NoExts,
}

/// The items of a found file's sheet.
const FOUND_OPEN: usize = 0;
const FOUND_FOLDER: usize = 1;
const FOUND_SHARE: usize = 2;
const FOUND_PATH: usize = 3;
const FOUND_BIN: usize = 4;

struct State {
    home: PathBuf,
    files: files::Files,
    /// The open sheet's items, in the order shown.
    sheet: Vec<Sheet>,
    words: Words,
    settings: Settings,
    apps: Apps,
    query: String,
    /// What the strip or the grid shows, by `AppCell::at`.
    shown: Vec<scour_apps::App>,
    rows: Vec<Row>,
    /// The files found, in the order drawn: the newest last.
    hits: Vec<Hit>,
    total: u64,
    held: Option<usize>,
    /// The engine's suggestions, and the words they answer.
    suggested: (String, Vec<String>),
    listed: Option<Instant>,
    /// When Back last closed something.
    backed: Option<Instant>,
    /// The extensions the open sheet offers, by chip.
    chips: Vec<String>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The last question for suggestions; an answer to an older one is dropped.
static ASKED: AtomicU64 = AtomicU64::new(0);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The window, wired and run until it closes.
pub fn run() -> Result<(), slint::PlatformError> {
    #[cfg(not(target_os = "android"))]
    if let Ok(path) = std::env::var("SCOUR_PHONE_SNAP") {
        return snap::shoot(&path);
    }
    service::start();
    let window = Phone::new()?;
    setup(&window, true);
    window.invoke_focus_query();
    window.run()
}

/// Everything but running: the palette, the words, the state, the wiring, and
/// the applications read — on a thread of their own when `threaded`.
fn setup(window: &Phone, threaded: bool) {
    theme::fill(window);
    let home = scour_device::home();
    let state = State {
        apps: Apps::new(&home),
        files: files::Files::new(&home),
        sheet: Vec::new(),
        words: Words::new(&scour_device::language()),
        settings: Settings::load(&home),
        home,
        query: String::new(),
        shown: Vec::new(),
        rows: Vec::new(),
        hits: Vec::new(),
        total: 0,
        held: None,
        suggested: (String::new(), Vec::new()),
        listed: None,
        backed: None,
        chips: Vec::new(),
    };
    STATE.with(|s| *s.borrow_mut() = Some(state));
    label(window);
    wire(window);
    wire_files(window);
    if threaded {
        list(window);
    } else {
        let installed = scour_apps::installed();
        with(|s| {
            s.apps.installed = installed;
            s.listed = Some(Instant::now());
        });
    }
    if let Ok(q) = std::env::var("SCOUR_PHONE_QUERY") {
        window.set_query(q.as_str().into());
        with(|s| s.query = q);
    }
    show(window);
}

/// The phone's door: the activity's glue calls it on its own thread.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    to_logcat();
    if let Err(e) = slint::android::init(app) {
        eprintln!("scour: the window could not start: {e}");
        return;
    }
    // `directories` finds no home on Android, and what reads `HOME` would
    // write at the root: the app's own folder stands in, as docs/ANDROID.md
    // §1 says. SAFETY: before any thread of Scour's starts; the activity's
    // own threads read no environment.
    unsafe { std::env::set_var("HOME", scour_device::home()) };
    if let Err(e) = run() {
        eprintln!("scour: {e}");
    }
}

/// What Scour writes to stdout and stderr, a panic's message too, sent to
/// the system log under `scour`: an app's own streams go nowhere on Android.
#[cfg(target_os = "android")]
fn to_logcat() {
    use std::io::BufRead;
    use std::os::fd::AsRawFd;
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(
            prio: i32,
            tag: *const libc::c_char,
            text: *const libc::c_char,
        ) -> i32;
    }
    let Ok((reader, writer)) = std::io::pipe() else {
        return;
    };
    // SAFETY: both descriptors are open; `dup2` only renumbers.
    unsafe {
        libc::dup2(writer.as_raw_fd(), 1);
        libc::dup2(writer.as_raw_fd(), 2);
    }
    let _ = std::thread::Builder::new()
        .name("logcat".into())
        .spawn(move || {
            for line in std::io::BufReader::new(reader)
                .lines()
                .map_while(Result::ok)
            {
                let Ok(text) = std::ffi::CString::new(line) else {
                    continue;
                };
                // SAFETY: both strings are NUL-terminated and outlive the call.
                unsafe { __android_log_write(4, c"scour".as_ptr(), text.as_ptr()) };
            }
        });
}

fn label(w: &Phone) {
    with(|s| {
        let t = &s.words;
        w.set_hint(t.get("Search").into());
        w.set_settings_title(t.get("Settings").into());
        w.set_web_title(t.get("Web search").into());
        w.set_web_lead(t.get("What a query sends to the web, and where.").into());
        w.set_engine_label(t.get("Search engine").into());
        w.set_suggest_label(t.get("Suggestions while typing").into());
    });
    settings_page(w);
}

fn settings_page(w: &Phone) {
    with(|s| {
        let t = &s.words;
        let mut engines = vec![Choice {
            label: t.get("The phone's search").into(),
            on: s.settings.engine == scour_websearch::SYSTEM,
        }];
        engines.extend(scour_websearch::ENGINES.iter().map(|e| Choice {
            label: e.name.into(),
            on: s.settings.engine == e.id,
        }));
        w.set_engines(model(engines));
        w.set_suggest(model(vec![
            Choice {
                label: t.get("On").into(),
                on: s.settings.suggest,
            },
            Choice {
                label: t.get("Off").into(),
                on: !s.settings.suggest,
            },
        ]));
        let from = web::suggester(&s.settings);
        let note = if from.suggest("x").is_none() {
            t.with("{engine} offers no suggestions.", &[("engine", from.name)])
        } else {
            t.with(
                "Every letter typed goes to {engine}.",
                &[("engine", from.name)],
            )
        };
        w.set_suggest_note(note.into());
    });
}

fn wire(w: &Phone) {
    let weak = w.as_weak();
    w.on_edited(move |text| {
        let Some(w) = weak.upgrade() else { return };
        let begun = with(|s| {
            let begun = s.query.trim().is_empty() && !text.trim().is_empty();
            s.query = text.to_string();
            begun && s.listed.is_none_or(|t| t.elapsed() > STALE)
        });
        if begun == Some(true) {
            list(&w);
        }
        show(&w);
        ask_files(&w);
        ask_suggestions(&w);
    });
    let weak = w.as_weak();
    w.on_go(move || {
        let Some(w) = weak.upgrade() else { return };
        let first = with(|s| (!s.shown.is_empty() && !w.get_only_apps(), s.rows.len()));
        match first {
            Some((true, _)) => start(&w, 0),
            Some((false, n)) if n > 0 => line(&w, n - 1),
            _ => {}
        }
    });
    let weak = w.as_weak();
    w.on_app(move |at| {
        if let Some(w) = weak.upgrade() {
            start(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_app_held(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let named = with(|s| {
            s.held = Some(at as usize);
            s.shown.get(at as usize).map(|a| {
                (
                    a.name.clone(),
                    vec![
                        (s.words.get("App info"), Sheet::AppInfo),
                        (s.words.get("Uninstall"), Sheet::Uninstall),
                    ],
                )
            })
        });
        if let Some(Some((name, items))) = named {
            open_sheet(&w, name, items);
        }
    });
    let weak = w.as_weak();
    w.on_act(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let mut items = with(|s| std::mem::take(&mut s.sheet)).unwrap_or_default();
        close_sheet(&w);
        let item = (i >= 0 && (i as usize) < items.len()).then(|| items.swap_remove(i as usize));
        match item {
            Some(Sheet::NoExts) => {
                if let Some(q) = with(|s| capsules::no_exts(&s.query)) {
                    put_query(&w, q, false);
                }
            }
            Some(Sheet::File(act)) => file_act(&w, act),
            Some(Sheet::Found(hit, what)) => found_act(&w, &hit, what),
            Some(which) => {
                let app = with(|s| s.held.take().and_then(|at| s.shown.get(at).cloned())).flatten();
                if let Some(app) = app {
                    let _ = if matches!(which, Sheet::AppInfo) {
                        details(&app)
                    } else {
                        uninstall(&app)
                    };
                }
            }
            None => {}
        }
    });
    let weak = w.as_weak();
    w.on_capsule(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let Some(text) = with(|s| s.query.clone()) else {
            return;
        };
        match capsules::tap(&text, at as usize) {
            capsules::Tap::Query(q) => put_query(&w, q, false),
            capsules::Tap::Type(q) => put_query(&w, q, true),
            capsules::Tap::Exts => ext_sheet(&w),
        }
    });
    let weak = w.as_weak();
    w.on_chip(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| {
            let ext = s.chips.get(at as usize)?;
            Some(capsules::flip_ext(&s.query, ext))
        });
        if let Some(Some(q)) = q {
            put_query(&w, q, false);
            ext_sheet(&w);
        }
    });
    let weak = w.as_weak();
    w.on_close_sheet(move || {
        if let Some(w) = weak.upgrade() {
            close_sheet(&w);
        }
    });
    let weak = w.as_weak();
    w.on_file(move |i| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(Some(hit)) = with(|s| s.hits.get(i as usize).cloned()) {
            found_act(&w, &hit, FOUND_OPEN);
        }
    });
    let weak = w.as_weak();
    w.on_file_held(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let sheet = with(|s| {
            let hit = s.hits.get(i as usize)?.clone();
            let t = &s.words;
            let name = std::path::Path::new(&hit.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut items = vec![
                (t.get("Open"), FOUND_OPEN),
                (t.get("Open the folder"), FOUND_FOLDER),
            ];
            if !hit.is_dir {
                items.push((t.get("Share"), FOUND_SHARE));
            }
            items.extend([
                (t.get("Copy path"), FOUND_PATH),
                (t.get("To the bin"), FOUND_BIN),
            ]);
            Some((
                name,
                items
                    .into_iter()
                    .map(|(l, k)| (l, Sheet::Found(hit.clone(), k)))
                    .collect(),
            ))
        });
        if let Some(Some((name, items))) = sheet {
            open_sheet(&w, name, items);
        }
    });
    let weak = w.as_weak();
    w.on_line(move |i| {
        if let Some(w) = weak.upgrade() {
            line(&w, i as usize);
        }
    });
    let weak = w.as_weak();
    w.on_menu(move || {
        if let Some(w) = weak.upgrade() {
            settings_page(&w);
            w.set_page(1);
            w.invoke_focus_keys();
        }
    });
    let weak = w.as_weak();
    w.on_files(move || {
        if let Some(w) = weak.upgrade() {
            render_files(&w);
            w.set_page(2);
            // Off the query, so the keyboard goes with the page it typed on.
            w.invoke_focus_keys();
        }
    });
    let weak = w.as_weak();
    w.on_back(move || {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        let now = Instant::now();
        if with(|s| s.backed.is_some_and(|t| now.duration_since(t) < TWICE)) == Some(true) {
            return true;
        }
        if w.get_sheet() {
            close_sheet(&w);
        } else if w.get_page() == 2 {
            if with(|s| s.files.back()) == Some(true) {
                render_files(&w);
            } else {
                close_files(&w);
            }
        } else if w.get_page() != 0 {
            w.set_page(0);
            w.invoke_focus_query();
        } else if !w.get_query().is_empty() {
            w.set_query("".into());
            with(|s| s.query.clear());
            // The files found for it go too, as when the query is typed away.
            ask_files(&w);
        } else {
            return false;
        }
        with(|s| s.backed = Some(now));
        true
    });
    let weak = w.as_weak();
    w.on_pick_engine(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            s.settings.engine = match i {
                0 => scour_websearch::SYSTEM.to_owned(),
                n => scour_websearch::ENGINES
                    .get(n as usize - 1)
                    .map_or(scour_websearch::DEFAULT, |e| e.id)
                    .to_owned(),
            };
            s.suggested = (String::new(), Vec::new());
            s.settings.save(&s.home);
        });
        settings_page(&w);
        show(&w);
    });
    let weak = w.as_weak();
    w.on_pick_suggest(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            s.settings.suggest = i == 0;
            s.suggested = (String::new(), Vec::new());
            s.settings.save(&s.home);
        });
        settings_page(&w);
        show(&w);
    });
}

/// The sheet: a title and its items, each with what it does.
fn open_sheet(w: &Phone, title: String, items: Vec<(String, Sheet)>) {
    if items.is_empty() {
        return;
    }
    let labels: Vec<slint::SharedString> = items.iter().map(|(l, _)| l.as_str().into()).collect();
    with(|s| s.sheet = items.into_iter().map(|(_, k)| k).collect());
    w.set_sheet_title(title.into());
    w.set_sheet_acts(model(labels));
    w.set_sheet_chips(model(Vec::new()));
    w.set_sheet(true);
}

/// Extensions a chip each, four to a row; a tap puts one in the query's
/// `ext:` list or takes it out, and the sheet stays for the next. One the
/// query asks for that is not offered gets a chip of its own. Clear is
/// always there, so the sheet keeps its height and no chip moves from under
/// the finger.
fn ext_sheet(w: &Phone) {
    let Some((title, rows, clear)) = with(|s| {
        let asked = capsules::exts(&s.query);
        let mut chips: Vec<String> = capsules::EXTS.iter().map(|e| (*e).to_owned()).collect();
        chips.extend(
            asked
                .iter()
                .filter(|e| !chips.contains(e))
                .cloned()
                .collect::<Vec<_>>(),
        );
        let rows: Vec<ChipRow> = chips
            .chunks(CHIPS)
            .map(|row| ChipRow {
                chips: model(
                    row.iter()
                        .map(|e| Choice {
                            label: format!(".{e}").into(),
                            on: asked.contains(e),
                        })
                        .collect(),
                ),
            })
            .collect();
        s.chips = chips;
        s.sheet = vec![Sheet::NoExts];
        (s.words.get("Extension"), rows, s.words.get("Clear"))
    }) else {
        return;
    };
    w.set_sheet_title(title.into());
    w.set_sheet_acts(model(vec![clear.into()]));
    w.set_sheet_chips(model(rows));
    w.set_sheet(true);
}

/// The query as a capsule wrote it, searched at once; the caret after it,
/// and the keyboard up when a word is to be typed there.
fn put_query(w: &Phone, q: String, typing: bool) {
    w.set_query(q.as_str().into());
    if typing {
        w.invoke_type_query();
    }
    w.invoke_caret_to(i32::try_from(q.len()).unwrap_or(i32::MAX));
    with(|s| s.query = q);
    show(w);
    ask_files(w);
}

/// The sheet gone, and what its items and chips did forgotten.
fn close_sheet(w: &Phone) {
    w.set_sheet(false);
    with(|s| {
        s.sheet.clear();
        s.chips.clear();
    });
}

/// The capsules under the query, each lit when the query holds its term.
fn fill_capsules(w: &Phone) {
    let Some(caps) = with(|s| {
        let q = &s.query;
        (0..capsules::CAPSULES)
            .map(|at| {
                let on = capsules::on(q, at);
                let label = match at {
                    0 => s.words.get("Search inside"),
                    n if n <= capsules::KINDS.len() => {
                        let kind = capsules::KINDS[n - 1];
                        s.words
                            .get(scour_ui::lens::kind_label(kind).unwrap_or(kind))
                    }
                    _ => {
                        let asked = capsules::exts(q);
                        if asked.is_empty() {
                            s.words.get("Extension")
                        } else {
                            asked
                                .iter()
                                .map(|e| format!(".{e}"))
                                .collect::<Vec<_>>()
                                .join(" ")
                        }
                    }
                };
                Capsule {
                    label: label.into(),
                    on,
                    reads: at == 0,
                }
            })
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    w.set_capsules(model(caps));
}

fn file_sheet(w: &Phone, next: Option<(String, Vec<(String, files::Act)>)>) {
    if let Some((title, items)) = next {
        open_sheet(
            w,
            title,
            items
                .into_iter()
                .map(|(l, a)| (l, Sheet::File(a)))
                .collect(),
        );
    }
}

fn render_files(w: &Phone) {
    with(|s| files::render(w, &mut s.files, &s.words));
}

fn close_files(w: &Phone) {
    w.set_page(0);
    w.invoke_focus_query();
}

fn file_act(w: &Phone, act: files::Act) {
    let next = with(|s| files::act(w, &mut s.files, act, &s.words)).flatten();
    render_files(w);
    file_sheet(w, next);
}

/// The file manager's page, wired to its state in `files.rs`. A tap first
/// clears the last notice, unless work is still running under it.
fn wire_files(w: &Phone) {
    let ex = w.global::<Explorer>();
    let weak = w.as_weak();
    ex.on_up(move || {
        let Some(w) = weak.upgrade() else { return };
        if with(|s| {
            files::quiet(&mut s.files);
            s.files.back()
        }) == Some(true)
        {
            render_files(&w);
        } else {
            close_files(&w);
        }
    });
    let weak = w.as_weak();
    ex.on_menu(move || {
        let Some(w) = weak.upgrade() else { return };
        let next = with(|s| {
            (
                w.global::<Explorer>().get_title().to_string(),
                files::menu(&s.files, &s.words),
            )
        });
        file_sheet(&w, next);
    });
    let weak = w.as_weak();
    ex.on_place(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            files::quiet(&mut s.files);
            files::place(&mut s.files, i as usize)
        });
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_open(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let next = with(|s| {
            files::quiet(&mut s.files);
            files::open(&mut s.files, i as usize, &s.words)
        });
        render_files(&w);
        file_sheet(&w, next.flatten());
    });
    let weak = w.as_weak();
    ex.on_held(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::held(&mut s.files, i as usize));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_other_open(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            files::quiet(&mut s.files);
            files::other_open(&mut s.files, i as usize, &s.words)
        });
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_swap(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::swap(&mut s.files));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_tab(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::tab(&mut s.files, i as usize));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_tool(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let next = with(|s| files::tool(&w, &mut s.files, i as usize, &s.words)).flatten();
        render_files(&w);
        file_sheet(&w, next);
    });
    let weak = w.as_weak();
    ex.on_cancel_bar(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::cancel_bar(&mut s.files));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_notice_tapped(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::notice_tapped(&mut s.files, &s.words));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_prompt_ok(move |text| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::named(&w, &mut s.files, &text, &s.words));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_prompt_cancel(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::unasked(&mut s.files));
        render_files(&w);
    });
}

/// Reads the applications on a thread of its own: drawing a hundred icons the
/// first time takes the phone a moment.
fn list(w: &Phone) {
    with(|s| s.listed = Some(Instant::now()));
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let installed = scour_apps::installed();
        let _ = weak.upgrade_in_event_loop(move |w| {
            with(|s| s.apps.installed = installed);
            show(&w);
        });
    });
}

fn show(w: &Phone) {
    let now = now();
    let Some((only, cells, lines, files)) = with(|s| {
        let (only, apps) = s.apps.pick(&s.query, now);
        let cells: Vec<AppCell> = apps
            .iter()
            .enumerate()
            .map(|(i, a)| s.apps.cell(i, a))
            .collect();
        let suggested = if s.suggested.0 == s.query.trim() {
            s.suggested.1.clone()
        } else {
            Vec::new()
        };
        let found = apps.len() + usize::try_from(s.total).unwrap_or(usize::MAX);
        s.rows = web::rows(&s.query, found, &s.settings, &suggested, &s.words);
        s.shown = apps;
        let volumes = scour_device::volumes();
        let files: Vec<FileRow> = if only {
            Vec::new()
        } else {
            s.hits
                .iter()
                .map(|h| found::row(h, &s.words, &volumes))
                .collect()
        };
        (
            only,
            cells,
            s.rows.iter().map(|r| r.line.clone()).collect::<Vec<Line>>(),
            files,
        )
    }) else {
        return;
    };
    w.set_found(model(files));
    w.set_only_apps(only);
    if only {
        w.set_grid(model(apps::rows(cells)));
        w.set_strip(model(Vec::new()));
    } else {
        w.set_strip(model(cells));
        w.set_grid(model(Vec::new()));
    }
    w.set_lines(model(lines));
    fill_capsules(w);
}

/// Asks the service for the query's files; an empty query, `content:` with
/// no word yet, or one for the applications alone, shows none at once.
fn ask_files(w: &Phone) {
    let Some(query) = with(|s| {
        let q = s.query.trim().to_owned();
        if q.is_empty()
            || capsules::waiting(&q)
            || matches!(
                scour_ui::apps::ask_from_a_letter(&q),
                scour_ui::apps::Ask::Only(_)
            )
        {
            s.hits.clear();
            s.total = 0;
            return None;
        }
        Some(q)
    }) else {
        return;
    };
    let Some(query) = query else {
        show(w);
        return;
    };
    ask_query(w, query, Instant::now());
}

/// Asks the service for `query`'s files and shows them, and while it reads
/// files for a `content:` term, asks again for what it has found since —
/// until `READING` after `begun`.
fn ask_query(w: &Phone, query: String, begun: Instant) {
    let weak = w.as_weak();
    found::ask(query.clone(), move |answer| {
        let found::Answer {
            mut hits,
            total,
            reading,
        } = answer;
        hits.reverse();
        let _ = weak.upgrade_in_event_loop(move |w| {
            let current = with(|s| {
                let current = s.query.trim() == query;
                if current {
                    s.hits = hits;
                    s.total = total;
                }
                current
            });
            if current != Some(true) {
                return;
            }
            show(&w);
            // The service is still reading files for a `content:` term:
            // asked again, it has found more. A newer query drops this one.
            if reading && begun.elapsed() < READING {
                let weak = w.as_weak();
                slint::Timer::single_shot(AGAIN, move || {
                    if let Some(w) = weak.upgrade()
                        && with(|s| s.query.trim() == query) == Some(true)
                    {
                        ask_query(&w, query, begun);
                    }
                });
            }
        });
    });
}

/// A found file's sheet, or a tap on it: opened, its folder opened in the
/// file manager, shared, its path copied, or put in the bin.
fn found_act(w: &Phone, hit: &Hit, what: usize) {
    let path = PathBuf::from(&hit.path);
    let folder = |w: &Phone, at: &std::path::Path| {
        with(|s| files::open_at(&mut s.files, at));
        render_files(w);
        w.set_page(2);
        w.invoke_focus_keys();
    };
    match what {
        FOUND_OPEN if hit.is_dir => folder(w, &path),
        FOUND_OPEN => {
            let _ = scour_device::open_file(&path);
        }
        FOUND_FOLDER => folder(w, path.parent().unwrap_or(&path)),
        FOUND_SHARE => {
            let _ = scour_device::share(std::slice::from_ref(&path));
        }
        FOUND_PATH => {
            let _ = scour_device::copy(&hit.path);
        }
        FOUND_BIN => {
            with(|s| files::to_bin(&mut s.files, std::slice::from_ref(&path), &s.words));
            ask_files(w);
        }
        _ => {}
    }
}

/// Asks the engine for suggestions when they are on and the query is words
/// the web would be offered.
fn ask_suggestions(w: &Phone) {
    let Some(Some((words, url))) = with(|s| {
        let words = s.query.trim().to_owned();
        let plain = s
            .rows
            .iter()
            .any(|r| matches!(r.does, Does::Search(_)) && r.line.kind == 1);
        if !s.settings.suggest || !plain {
            return None;
        }
        web::suggester(&s.settings)
            .suggest(&words)
            .map(|url| (words, url))
    }) else {
        return;
    };
    let asked = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = w.as_weak();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        if ASKED.load(Ordering::SeqCst) != asked {
            return;
        }
        let Ok(answer) = scour_device::fetch(&url) else {
            return;
        };
        let found = scour_websearch::suggestions(&answer, &words, SUGGESTIONS);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if ASKED.load(Ordering::SeqCst) != asked {
                return;
            }
            let current = with(|s| {
                let current = s.query.trim() == words;
                if current {
                    s.suggested = (words, found);
                }
                current
            });
            if current == Some(true) {
                show(&w);
            }
        });
    });
}

fn start(w: &Phone, at: usize) {
    let Some(Some(app)) = with(|s| s.shown.get(at).cloned()) else {
        return;
    };
    if scour_apps::start(&app).is_ok() {
        with(|s| {
            s.apps.started(&app, now());
            s.query.clear();
        });
        w.set_query("".into());
        show(w);
    }
}

fn line(w: &Phone, i: usize) {
    let Some(Some(does)) = with(|s| {
        s.rows.get(i).map(|r| match &r.does {
            Does::Copy(t) => Does::Copy(t.clone()),
            Does::Search(t) => Does::Search(t.clone()),
            Does::Open(t) => Does::Open(t.clone()),
        })
    }) else {
        return;
    };
    let _ = match does {
        Does::Copy(text) => scour_device::copy(&text),
        Does::Open(url) => scour_device::open(&url),
        Does::Search(words) => {
            let Some(chosen) = with(|s| web::chosen(&s.settings)) else {
                return;
            };
            match chosen {
                Some(engine) => scour_device::open(&engine.search(&words)),
                None => {
                    let fallback = scour_websearch::engine(scour_websearch::FALLBACK)
                        .map(|e| e.search(&words));
                    scour_device::web_search(&words, &fallback.unwrap_or_default())
                }
            }
        }
    };
    let _ = w;
}

#[cfg(target_os = "android")]
fn details(app: &scour_apps::App) -> std::io::Result<()> {
    scour_apps::details(app)
}

#[cfg(target_os = "android")]
fn uninstall(app: &scour_apps::App) -> std::io::Result<()> {
    scour_apps::uninstall(app)
}

#[cfg(not(target_os = "android"))]
fn details(_: &scour_apps::App) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "android"))]
fn uninstall(_: &scour_apps::App) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
