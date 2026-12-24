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
    AccountLine, Act, AppCell, AppRow, Badge, Capsule, Card, CardAct, ChipRow, Choice, DirSlot,
    Disk, Example, Explorer, Fact, FileRow, FileSlot, Letter, Line, Mark, PageShown, PastLine,
    Peek, PersonRow, Phone, QPiece, RailPage, Scheme, Setting, SheetRow, TextLine, Theme, Way,
    Welcome,
};

mod add;
mod answers;
mod apps;
mod archive_extract;
mod book;
mod calls;
mod capsules;
mod carry;
mod field;
mod files;
mod found;
mod kept;
mod list;
mod own;
mod past;
mod peek;
mod peek_archive;
mod peek_dir;
mod peek_flow;
mod peek_media;
mod people;
mod pick;
mod reach;
mod service;
mod settings;
#[cfg(target_os = "android")]
mod shelf;
#[cfg(not(target_os = "android"))]
mod snap;
mod text;
mod texts;
mod theme;
mod thumbs;
mod web;
mod welcome;

use apps::Apps;
use scour_core::Hit;
use settings::Settings;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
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
/// …for this long at most: the service itself reads for 15 s nobody has
/// asked for, and a minute after "go on".
const READING: Duration = Duration::from_secs(90);
/// A search out this long is said on the status line: one answered sooner
/// would only flicker there.
const SLOW: Duration = Duration::from_millis(150);
/// How long after the app changes a field's text the keyboard is told to
/// start over: Slint hands the new text on first.
const KEYBOARD: Duration = Duration::from_millis(60);
/// Extension chips to a row of their sheet.
const CHIPS: usize = 4;
/// The service is asked how far the index is this often.
const TICK: Duration = Duration::from_secs(2);
/// How long the first tick asks again for a service still starting.
const STARTING: Duration = Duration::from_secs(3);
/// The empty query's files: the newest, none hidden.
const HOME: &str = "file: !path:/.";
/// What a found file's menu offers on a phone, out of the desktop's table:
/// the rest need a pointer, a second window or a report.
const MENU: &[&str] = &[
    "open",
    "open-with",
    "folder",
    "search-here",
    "search-kind",
    "copy-path",
    "copy-name",
    "send",
    "details",
    "rename",
    "trash",
];

/// What an item of the open sheet does.
enum Sheet {
    /// The held application, started.
    Open,
    /// One of the held application's shortcuts, by where it is among them.
    Shortcut(usize),
    /// Shortcuts are the home app's: the system's page that chooses it.
    MakeHome,
    /// First in the strip while nothing is typed, or no more.
    Pin,
    Rename,
    Tags,
    Hide,
    /// Kept out of the history, or counted again.
    Quiet,
    AppInfo,
    Uninstall,
    File(files::Act),
    /// A found file's menu item: where it is among those found, the file,
    /// and the item's id in `scour_ui::menu`.
    Menu(usize, Hit, &'static str),
    /// Every extension out of the query.
    NoExts,
    /// A person's: call, write, open in the contacts app, copy.
    Person(book::Act),
}

/// What the text asked for will be.
enum Asking {
    /// A name for the application, and its own name.
    Rename(String, String),
    Tags(String),
    /// The address of the person's own search engine.
    Engine,
    /// Custom destination folder name under `base` for extracting `targets` from `archive`.
    ExtractDir {
        archive: PathBuf,
        base: PathBuf,
        targets: Vec<String>,
    },
}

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
    /// The held application's shortcuts, as its sheet offers them.
    shortcuts: Vec<scour_apps::Action>,
    /// A name or tags being asked for, and for which application.
    asking: Option<Asking>,
    /// The query grew with its last change: typed, not taken back.
    grew: bool,
    /// What the settings file's last write or read came to, said on its
    /// card until the next.
    carried: Option<String>,
    rows: Vec<Row>,
    /// Paged search hits (rank 0 newest/best) and the fixed slot model over them.
    list: list::FileList,
    query_gen: u64,
    active_sent: String,
    active_sort: String,
    rewind: bool,
    page_cost_us: u64,
    total: u64,
    capped: bool,
    took_us: u64,
    /// What the whole system holds besides one's own files, while only those
    /// are shown.
    elsewhere: Option<scour_core::Elsewhere>,
    answered: bool,
    /// The query a search is out for, and whether it has been out long
    /// enough to say so.
    pending: Option<String>,
    slow: bool,
    /// How far the files of a `content:` query are read.
    read: Read,
    /// The disks, as `show` last read them: the field's place capsules say
    /// them short.
    volumes: Vec<scour_device::Volume>,
    /// The pieces the field last drew: an unchanged layout is not drawn again.
    drawn: Vec<QPiece>,
    /// The content row's capsules as last drawn.
    drawn_inside: Vec<QPiece>,
    /// The searches remembered, newest first: every face's list.
    past: Vec<String>,
    /// What the rows of the "+" sheet do.
    picks: Vec<add::Pick>,
    /// The service's cache of documents' text, as last asked.
    kept: Option<kept::Kept>,
    thumbs: thumbs::Thumbs,
    /// The service's state, asked every `TICK`.
    status: Option<scour_core::Status>,
    /// All files may be read.
    access: bool,
    /// The notifications' listener is allowed, as last asked.
    belled: bool,
    /// The found file shown whole.
    peek: Option<peek::Peeked>,
    /// Virtualized sibling strip for the open file's folder.
    peek_dir: peek_dir::PeekDir,
    /// The status line's clock.
    ticking: Option<slint::Timer>,
    held: Option<usize>,
    /// The engine's suggestions, and the words they answer.
    suggested: (String, Vec<String>),
    listed: Option<Instant>,
    /// When Back last closed something.
    backed: Option<Instant>,
    /// The extensions the open sheet offers, by chip.
    chips: Vec<String>,
    /// The address book, when it is searched.
    book: book::Book,
    /// The missed calls, counted or read.
    calls: calls::Calls,
    /// The messages not yet read, counted or read.
    texts: texts::Texts,
    /// Another app's request for a file, while Scour is its picker.
    pick: Option<pick::Picking>,
}

/// The reading of a `content:` query, as the status line says it.
#[derive(Default)]
struct Read {
    /// The query it is for.
    query: String,
    /// Files read so far, and how many the rest of the query names.
    files: u64,
    of: Option<u64>,
    stage: Option<scour_core::ReadingStage>,
    /// Stopped from here: no longer asked for.
    stopped: bool,
    /// From the first question to the answer that ended it.
    took: Option<Duration>,
    /// The service's count of files taken from the kept text and read,
    /// when this reading began; and this reading's own share, once ended.
    base: (u64, u64),
    documents: Option<(u64, u64)>,
}

impl Read {
    fn running(&self) -> bool {
        !self.stopped && self.stage == Some(scour_core::ReadingStage::Running)
    }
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
    #[cfg(target_os = "android")]
    first_frame(&window);
    let asked = scour_device::asked();
    let picking = asked.is_some();
    setup(&window, true, asked);
    // The picker's query is its own, not the empty one the status tick
    // asks for: asked here, and again by the tick until the service answers.
    if picking {
        ask_files(&window);
    }
    // Under the first screen the keyboard would cover its button; and it
    // stays down when the setting says so.
    if !window.get_welcome() && with(|s| s.settings.keyboard).unwrap_or(true) {
        window.invoke_focus_query();
    }
    window.run()
}

/// When Rust was first entered: the activity's glue calls `android_main`.
#[cfg(target_os = "android")]
static ENTERED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// A surface the system gave has had no frame yet: the activity keeps the
/// start screen over it until told (`scour_device::drawn`, `Scour.java`).
#[cfg(target_os = "android")]
static OWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The activity told of each new surface's first frame; and when the very
/// first was drawn, in the log: from the process's start, what a person
/// waits from the tap with the system's own start counted, and from Rust's
/// entry, what is Scour's.
#[cfg(target_os = "android")]
fn first_frame(window: &Phone) {
    let mut drawn = false;
    let set = window.window().set_rendering_notifier(move |state, _| {
        if !matches!(state, slint::RenderingState::AfterRendering) {
            return;
        }
        if OWED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            scour_device::drawn();
        }
        if drawn {
            return;
        }
        drawn = true;
        let entered = ENTERED.get().map_or(0, |t| t.elapsed().as_millis());
        let started = since_start_ms().map_or("?".to_owned(), |ms| ms.to_string());
        eprintln!(
            "scour: the first frame drawn {started} ms after the process started, \
             {entered} ms after Rust was entered"
        );
    });
    if let Err(e) = set {
        eprintln!("scour: the first frame will not be timed: {e}");
    }
}

/// Milliseconds since this process was forked: its start, in the kernel's
/// ticks of a hundredth of a second (`USER_HZ`), against the time since boot.
#[cfg(target_os = "android")]
fn since_start_ms() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // After the name, which may hold spaces: the state is field 3, the
    // start field 22.
    let rest = &stat[stat.rfind(')')? + 2..];
    let ticks: u64 = rest.split(' ').nth(19)?.parse().ok()?;
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let up: f64 = uptime.split(' ').next()?.parse().ok()?;
    Some(((up * 1000.0) as u64).saturating_sub(ticks * 10))
}

/// Everything but running: the palette, the words, the state, the wiring, and
/// the applications read — on a thread of their own when `threaded`.
fn setup(window: &Phone, threaded: bool, asked: Option<scour_device::Asked>) {
    theme::fill(window);
    let home = scour_device::home();
    // A picker reads no address book: it gives files.
    let contacts = scour_device::contacts_allowed() && asked.is_none();
    let logged = scour_device::calls_allowed() && asked.is_none();
    let inbox = scour_device::texts_allowed() && asked.is_none();
    let mut settings = Settings::load(&home);
    let book_seen = book::seen(&mut settings, contacts);
    let calls_seen = calls::seen(&mut settings, logged);
    if texts::seen(&mut settings, inbox) || calls_seen || book_seen {
        settings.save(&home);
    }
    let state = State {
        apps: Apps::new(&home),
        files: files::Files::new(&home),
        sheet: Vec::new(),
        words: Words::new(&scour_device::language()),
        settings,
        home,
        query: String::new(),
        shown: Vec::new(),
        shortcuts: Vec::new(),
        asking: None,
        grew: false,
        carried: None,
        rows: Vec::new(),
        list: list::FileList::new(),
        query_gen: 0,
        active_sent: String::new(),
        active_sort: String::new(),
        rewind: false,
        page_cost_us: 0,
        total: 0,
        capped: false,
        took_us: 0,
        elsewhere: None,
        answered: true,
        pending: None,
        slow: false,
        read: Read::default(),
        volumes: scour_device::volumes(),
        drawn: Vec::new(),
        drawn_inside: Vec::new(),
        past: Vec::new(),
        picks: Vec::new(),
        kept: None,
        thumbs: thumbs::Thumbs::default(),
        status: None,
        access: scour_device::all_files(),
        belled: false,
        peek: None,
        peek_dir: peek_dir::PeekDir::new(),
        ticking: None,
        held: None,
        suggested: (String::new(), Vec::new()),
        listed: None,
        backed: None,
        chips: Vec::new(),
        book: book::Book::new(contacts),
        calls: calls::Calls::new(logged),
        texts: texts::Texts::new(inbox),
        pick: None,
    };
    STATE.with(|s| *s.borrow_mut() = Some(state));
    if let Some(slots) = with(|s| s.list.slots()) {
        window.set_slots(ModelRc::from(slots));
    }
    if let Some(dir_slots) = with(|s| s.peek_dir.slots()) {
        window
            .global::<Peek>()
            .set_dir_slots(ModelRc::from(dir_slots));
    }
    label(window);
    wire(window);
    wire_files(window);
    wire_peek(window);
    wire_welcome(window);
    book::wire(window);
    reach::wire(window);
    book::fill(window);
    // A picker has nothing of the launcher's: no applications, no people,
    // no first screen over the files — the status line says when access is
    // missing.
    let picking = asked.is_some();
    if !picking {
        if threaded {
            book::load(window);
            calls::load(window);
            texts::load(window);
        } else {
            with(book::load_now);
            with(calls::load_now);
            with(texts::load_now);
        }
    }
    if !picking && with(|s| !s.access || !s.settings.welcomed) == Some(true) {
        open_welcome(window);
    }
    if threaded {
        let timer = slint::Timer::default();
        let weak = window.as_weak();
        timer.start(slint::TimerMode::Repeated, TICK, move || {
            if let Some(w) = weak.upgrade() {
                tick(&w);
            }
        });
        with(|s| s.ticking = Some(timer));
        tick(window);
    }
    if !picking {
        if threaded {
            let weak = window.as_weak();
            scour_device::on_bells(move || {
                let _ = weak.upgrade_in_event_loop(|w| ring(&w));
            });
        }
        with(|s| {
            s.apps.bells = scour_device::bells();
            s.calls.counted = scour_device::missed_waiting();
            s.texts.counted = scour_device::texts_waiting();
        });
    }
    if picking {
        // No applications to list.
    } else if threaded {
        list(window);
    } else {
        let (installed, roles) = apps::listed();
        let since = scour_apps::first_installed();
        with(|s| {
            s.apps.installed = installed;
            s.apps.roles = roles;
            s.apps.since = since;
            s.listed = Some(Instant::now());
        });
    }
    if let Some(asked) = asked {
        pick::begin(window, asked);
    }
    if let Ok(q) = std::env::var("SCOUR_PHONE_QUERY") {
        let (name, row) = field::split(&q);
        with(|s| s.query = field::merged(&field::tidy(&name), row.as_ref()).0);
    }
    if threaded {
        archive_extract::init_cleanup();
        past::load(window);
        if !picking {
            kept::ahead(with(|s| s.settings.ahead).unwrap_or(true));
        }
        kept::sync_limits();
        reach::tell(window);
    }
    draw_field(window);
    show(window);
}

/// The phone's door: the activity's glue calls it on its own thread.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let _ = ENTERED.set(std::time::Instant::now());
    to_logcat();
    let activity = app.clone();
    scour_device::set_activity(move || activity.activity_as_ptr());
    let out_of_sight = |event: &slint::android::android_activity::PollEvent<'_>| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match event {
            PollEvent::Main(MainEvent::Stop | MainEvent::LowMemory) => {
                let _ = slint::invoke_from_event_loop(let_go);
            }
            PollEvent::Main(MainEvent::InitWindow { .. }) => {
                OWED.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {}
        }
    };
    if let Err(e) = slint::android::init_with_event_listener(app, out_of_sight) {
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

/// Out of sight, or the system short of memory: what is kept only to be
/// quick again is let go of — pictures, icons, documents' text read out of
/// its blocks. What the screen holds stays.
#[cfg(target_os = "android")]
fn let_go() {
    with(|s| {
        s.thumbs.let_go();
        s.apps.keep_icons_of(&[]);
    });
    std::thread::spawn(|| {
        scourd::keep_texts();
        scourd::let_go_of_texts();
        scour_device::collect();
    });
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
        w.set_tap_label(t.get("Tapping a found file").into());
        w.set_turn_label(t.get("Turning sideways").into());
        w.set_turn_note(
            t.get("Large screens: a tablet or an opened foldable turns, a phone stays upright.")
                .into(),
        );
        w.set_folder_strip_label(t.get("Folder strip in preview").into());
        w.set_folder_strip_note(
            t.get("Shows the folder's other files along the bottom, with the open file centered.")
                .into(),
        );
        w.set_launch_title(t.get("Applications").into());
        w.set_launch_lead(
            t.get("What the strip shows, and the apps hidden or kept out of it; an app's own, from a long press on it.")
                .into(),
        );
        let ex = w.global::<Explorer>();
        ex.set_ok_label(t.get("OK").into());
        ex.set_cancel_label(t.get("Cancel").into());
        w.set_hidden_label(t.get("Hidden").into());
        w.set_quiet_label(t.get("Kept out of the history").into());
        w.set_bring_back_label(t.get("Bring back").into());
        w.set_intro_label(t.get("How Scour works").into());
        w.set_carry_label(t.get("Settings file").into());
        w.set_carry_write_label(t.get("Write to the file").into());
        w.set_carry_read_label(t.get("Read from the file").into());
        w.set_inside_hint(t.get("Words to find inside files").into());
        w.set_past_title(t.get("Recent searches").into());
        w.set_past_clear(t.get("Clear history").into());
        w.set_remember_label(t.get("Remember searches").into());
        w.set_remember_note(
            t.get("Kept with the desktop's: opening a file or pressing Enter remembers the query.")
                .into(),
        );
        w.set_cache_label(t.get("Text of documents kept").into());
        w.set_cache_clear_label(t.get("Forget the kept text").into());
        w.set_ahead_label(t.get("Read ahead").into());
        w.set_ahead_note(
            t.get("Documents are read before they are searched for, so the first search inside is as quick as the second: only while the phone charges and Scour is not in use.")
                .into(),
        );
        w.set_zip_preview_label(t.get("Largest file previewed inside ZIP").into());
        w.set_zip_preview_note(
            t.get("Entries larger than this inside a .zip archive show a size warning instead of being unpacked for preview.")
                .into(),
        );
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
        let own = web::own_engine(&s.settings);
        engines.push(Choice {
            label: own
                .map_or_else(
                    || t.get("Your own…"),
                    |url| t.with("Your own: {host}", &[("host", &web::host(url))]),
                )
                .into(),
            on: own.is_some(),
        });
        w.set_engine_chosen(
            engines
                .iter()
                .find(|c| c.on)
                .map(|c| c.label.clone())
                .unwrap_or_default(),
        );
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
        w.set_tap(model(vec![
            Choice {
                label: t.get("Preview").into(),
                on: s.settings.peek_on_tap,
            },
            Choice {
                label: t.get("Open").into(),
                on: !s.settings.peek_on_tap,
            },
        ]));
        w.set_turn(model(
            settings::TURNS
                .iter()
                .zip(["Large screens", "Never", "Always"])
                .map(|(id, label)| Choice {
                    label: t.get(label).into(),
                    on: s.settings.turn == *id,
                })
                .collect(),
        ));
        w.set_folder_strip(model(vec![
            Choice {
                label: t.get("On").into(),
                on: s.settings.folder_strip,
            },
            Choice {
                label: t.get("Off").into(),
                on: !s.settings.folder_strip,
            },
        ]));
        w.set_past_auto(s.settings.past_auto);
        w.set_remember(model(vec![
            Choice {
                label: t.get("By button").into(),
                on: s.settings.remember && !s.settings.past_auto,
            },
            Choice {
                label: t.get("Automatic").into(),
                on: s.settings.remember && s.settings.past_auto,
            },
            Choice {
                label: t.get("Off").into(),
                on: !s.settings.remember,
            },
        ]));
        w.set_ahead(model(vec![
            Choice {
                label: t.get("While charging").into(),
                on: s.settings.ahead,
            },
            Choice {
                label: t.get("Off").into(),
                on: !s.settings.ahead,
            },
        ]));
        let mark = scour_ui::format::decimal_mark(if t.comma() { "tr" } else { "en" });
        let max = s.kept.as_ref().map_or(0, |k| k.max_mb);
        w.set_cache_sizes(model(
            kept::SIZES
                .iter()
                .map(|&mb| Choice {
                    label: scour_ui::format::size(u64::from(mb) << 20, mark).into(),
                    on: mb == max,
                })
                .collect(),
        ));
        let note = match &s.kept {
            None => String::new(),
            Some(k) if !k.on => t.get("Off: every search inside reads the files again."),
            Some(k) => t.with(
                "{n} documents kept, {size}: a second search inside them opens no file.",
                &[
                    ("n", &t.grouped(k.documents)),
                    ("size", &scour_ui::format::size(k.disk, mark)),
                ],
            ),
        };
        w.set_cache_note(note.into());
        let zip_max = match s.kept.as_ref().map_or(0, |k| k.zip_preview_max_mb) {
            0 => 16,
            n => n,
        };
        w.set_zip_preview_sizes(model(
            kept::ZIP_PREVIEW_SIZES
                .iter()
                .map(|&mb| Choice {
                    label: scour_ui::format::size(u64::from(mb) << 20, mark).into(),
                    on: mb == zip_max,
                })
                .collect(),
        ));
        let on_off = |on: bool| {
            vec![
                Choice {
                    label: t.get("On").into(),
                    on,
                },
                Choice {
                    label: t.get("Off").into(),
                    on: !on,
                },
            ]
        };
        let histories = settings::APP_HISTORIES
            .iter()
            .zip(["Both", "Recent", "Frequent", "Frozen"])
            .map(|(id, label)| Choice {
                label: t.get(label).into(),
                on: s.settings.app_history == *id,
            })
            .collect();
        w.set_launch(model(vec![
            Setting {
                label: t.get("History while nothing is typed").into(),
                note: t
                    .get("After the pinned. Frozen: as it stands, nothing more counted.")
                    .into(),
                choices: model(histories),
            },
            Setting {
                label: t.get("Start a single app found").into(),
                note: t
                    .get("Typing that leaves one app and nothing else starts it.")
                    .into(),
                choices: model(on_off(s.settings.open_alone)),
            },
            Setting {
                label: t.get("Keyboard up at start").into(),
                note: SharedString::default(),
                choices: model(on_off(s.settings.keyboard)),
            },
            Setting {
                label: t.get("Notifications counted on icons").into(),
                note: if s.belled {
                    t.get("Only how many is read, never what a notification says.")
                } else {
                    t.get("Android has to allow it first: On opens that page.")
                }
                .into(),
                choices: model(on_off(s.settings.badges && s.belled)),
            },
            Setting {
                label: t.get("Missed calls").into(),
                note: calls::said(s).into(),
                choices: model(
                    settings::MISSED
                        .iter()
                        .zip(["Who called", "How many", "Off"])
                        .map(|(id, label)| Choice {
                            label: t.get(label).into(),
                            on: s.settings.missed == *id,
                        })
                        .collect(),
                ),
            },
            Setting {
                label: t.get("Unread messages").into(),
                note: texts::said(s).into(),
                choices: model(
                    settings::MISSED
                        .iter()
                        .zip(["Who wrote", "How many", "Off"])
                        .map(|(id, label)| Choice {
                            label: t.get(label).into(),
                            on: s.settings.texts == *id,
                        })
                        .collect(),
                ),
            },
        ]));
        let named = |ids: &[String]| -> Vec<SharedString> {
            ids.iter()
                .map(|id| {
                    s.apps
                        .installed
                        .iter()
                        .find(|a| a.id == *id)
                        .map_or_else(|| id.as_str().into(), |a| a.name.as_str().into())
                })
                .collect()
        };
        w.set_hidden_apps(model(named(&s.apps.own.hidden)));
        w.set_quiet_apps(model(named(&s.apps.own.unrecorded)));
        let file = scour_device::downloads().join(carry::NAME);
        let written = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let place = format!("Download/{}", carry::NAME);
        let mut note = match written {
            Some(secs) => t.with(
                "{file}, written {when}.",
                &[("file", &place), ("when", &scour_ui::format::stamp(secs))],
            ),
            None => t.with("{file}: none yet.", &[("file", &place)]),
        };
        if let Some(said) = &s.carried {
            note = format!("{said} {note}");
        }
        note.push(' ');
        note.push_str(&t.get(
            "Reading it takes its choices; web suggestions and the address book stay as set here.",
        ));
        w.set_carry_note(note.into());
    });
    book::fill(w);
}

fn wire(w: &Phone) {
    let weak = w.as_weak();
    w.on_edited(move |text| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| {
            let (name, row) = field::split(&s.query);
            let laid = field::lay(&name, row.is_some());
            let name = field::tidy(&field::typed(&name, &laid, &text));
            field::merged(&name, row.as_ref())
        });
        if let Some((q, moved)) = q {
            set_query(&w, q);
            // `content:` typed in the name field: its words are the row's.
            if moved {
                w.invoke_focus_content();
            }
        }
    });
    let weak = w.as_weak();
    w.on_piece_tapped(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_name(&s.query, |n, l| field::edit(n, l, at as usize)));
        if let Some(Some(q)) = q {
            put_query(&w, q, true);
        }
    });
    let weak = w.as_weak();
    w.on_piece_removed(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_name(&s.query, |n, l| field::without(n, l, at as usize)));
        if let Some(Some(q)) = q {
            put_query(&w, q, false);
        }
    });
    let weak = w.as_weak();
    w.on_field_back(move || {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_name(&s.query, field::back));
        if let Some(Some(q)) = q {
            put_query(&w, q, true);
        }
    });
    let weak = w.as_weak();
    w.on_content_edited(move |text| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_row(&s.query, |r| Some(field::row_typed(r, &text))));
        if let Some(Some(q)) = q {
            set_query(&w, q);
            w.invoke_inside_end();
        }
    });
    let weak = w.as_weak();
    w.on_content_piece_tapped(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_row(&s.query, |r| field::row_edit(r, at as usize)));
        if let Some(Some(q)) = q {
            set_query(&w, q);
            w.invoke_focus_content();
        }
    });
    let weak = w.as_weak();
    w.on_content_piece_removed(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_row(&s.query, |r| field::row_without(r, at as usize)));
        if let Some(Some(q)) = q {
            set_query(&w, q);
        }
    });
    let weak = w.as_weak();
    w.on_content_back(move || {
        let Some(w) = weak.upgrade() else { return };
        let q = with(|s| on_row(&s.query, field::row_back));
        if let Some(Some(q)) = q {
            set_query(&w, q);
        }
    });
    let weak = w.as_weak();
    w.on_content_closed(move || {
        let Some(w) = weak.upgrade() else { return };
        if let Some(q) = with(|s| field::split(&s.query).0) {
            set_query(&w, q);
            w.invoke_focus_query();
        }
    });
    let weak = w.as_weak();
    w.on_content_act(move || {
        if let Some(w) = weak.upgrade() {
            stop_or_go_on(&w);
        }
    });
    w.on_typing_moved(restart_keyboard);
    let weak = w.as_weak();
    w.on_content_done(move || {
        let Some(w) = weak.upgrade() else { return };
        past::remember(&w);
        w.invoke_focus_keys();
    });
    let weak = w.as_weak();
    w.on_cleared(move || {
        let Some(w) = weak.upgrade() else { return };
        close_sheet(&w);
        with(|s| {
            if s.settings.sort != settings::SORTS[0] {
                s.settings.sort = settings::SORTS[0].to_owned();
                s.settings.save(&s.home);
            }
        });
        set_query(&w, String::new());
        w.invoke_type_query();
    });
    let weak = w.as_weak();
    w.on_add(move || {
        if let Some(w) = weak.upgrade() {
            add::fields(&w);
        }
    });
    let weak = w.as_weak();
    w.on_sheet_row(move |i| {
        if let Some(w) = weak.upgrade() {
            add::picked(&w, i as usize);
        }
    });
    let weak = w.as_weak();
    w.on_sheet_up(move || {
        if let Some(w) = weak.upgrade() {
            add::fields(&w);
        }
    });
    let weak = w.as_weak();
    w.on_past_taken(move |i| {
        let Some(w) = weak.upgrade() else { return };
        w.set_past_open(false);
        // A space after it, so its last filter is a capsule and not being written.
        if let Some(Some(q)) = with(|s| s.past.get(i as usize).cloned()) {
            put_query(&w, format!("{} ", field::remembered(&q)), true);
        }
    });
    let weak = w.as_weak();
    w.on_past_removed(move |i| {
        if let Some(w) = weak.upgrade() {
            past::forget(&w, Some(i as usize));
        }
    });
    let weak = w.as_weak();
    w.on_past_cleared(move || {
        if let Some(w) = weak.upgrade() {
            past::forget(&w, None);
        }
    });
    let weak = w.as_weak();
    w.on_go(move || {
        let Some(w) = weak.upgrade() else { return };
        past::remember(&w);
        let first = with(|s| (!s.shown.is_empty() && !w.get_only_apps(), s.rows.len()));
        match first {
            Some((true, _)) => start(&w, 0),
            Some((false, n)) if n > 0 => line(&w, n - 1),
            _ => {}
        }
    });
    let weak = w.as_weak();
    w.on_app(move |at| {
        let Some(w) = weak.upgrade() else { return };
        if at == apps::ALL {
            put_query(&w, "app: ".to_owned(), false);
        } else if at >= 0 {
            start(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_app_held(move |at| {
        let Some(w) = weak.upgrade() else { return };
        let named = with(|s| {
            s.held = Some(at as usize);
            let app = usize::try_from(at).ok().and_then(|at| s.shown.get(at))?;
            let mut items = vec![(s.words.get("Open"), Sheet::Open)];
            // Its shortcuts below Open; while another app is the home app,
            // which alone is given them, one line that says so where the
            // app has some.
            s.shortcuts = match shortcuts(app) {
                Some(given) => given,
                None => {
                    if declares_shortcuts(app) {
                        items.push((
                            s.words.get("Shortcuts: make Scour the home app"),
                            Sheet::MakeHome,
                        ));
                    }
                    Vec::new()
                }
            };
            items.extend(
                s.shortcuts
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (a.name.clone(), Sheet::Shortcut(i))),
            );
            let own = &s.apps.own;
            let pin = if own.is_pinned(&app.id) {
                "Unpin from the strip"
            } else {
                "Pin to the strip"
            };
            let quiet = if own.is_unrecorded(&app.id) {
                "Count in the history"
            } else {
                "Keep out of the history"
            };
            items.push((s.words.get(pin), Sheet::Pin));
            items.push((s.words.get("Rename"), Sheet::Rename));
            items.push((s.words.get("Tags"), Sheet::Tags));
            items.push((s.words.get("Hide"), Sheet::Hide));
            items.push((s.words.get(quiet), Sheet::Quiet));
            items.push((s.words.get("App info"), Sheet::AppInfo));
            items.push((s.words.get("Uninstall"), Sheet::Uninstall));
            Some((app.name.clone(), items))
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
            Some(Sheet::Person(act)) => book::run(&act),
            Some(Sheet::Menu(at, hit, id)) => menu_act(&w, at, &hit, id),
            Some(Sheet::Open) => {
                if let Some(Some(at)) = with(|s| s.held.take()) {
                    start(&w, at);
                }
            }
            Some(Sheet::Shortcut(i)) => {
                let held = with(|s| {
                    let app = s.held.take().and_then(|at| s.shown.get(at).cloned())?;
                    Some((app, s.shortcuts.get(i).cloned()?))
                })
                .flatten();
                if let Some((app, action)) = held
                    && scour_apps::start_action(&app, &action).is_ok()
                {
                    with(|s| s.query.clear());
                    draw_field(&w);
                    show(&w);
                }
            }
            Some(Sheet::MakeHome) => {
                with(|s| s.held = None);
                let _ = scour_device::open_settings("android.settings.HOME_SETTINGS");
            }
            Some(
                which @ (Sheet::Pin | Sheet::Hide | Sheet::Quiet | Sheet::Rename | Sheet::Tags),
            ) => {
                own_act(&w, which);
            }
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
        // Inside files: the name field's words copied to the content row,
        // or the row closed and the name field's words left.
        if at == 0 {
            let open = field::split(&text).1.is_some();
            if let capsules::Tap::Query(q) = capsules::tap(&text, 0) {
                put_query(&w, q, false);
            }
            if open {
                w.invoke_focus_query();
            } else {
                w.invoke_focus_content();
            }
            return;
        }
        match capsules::tap(&text, at as usize) {
            capsules::Tap::Query(q) => put_query(&w, q, false),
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
        let Ok(at) = usize::try_from(i) else { return };
        if pick::picking() {
            pick::tapped(&w, at);
            return;
        }
        past::remember(&w);
        let Some(Some((hit, peeks))) = with(|s| Some((s.list.hit_at(at)?, s.settings.peek_on_tap)))
        else {
            return;
        };
        // A folder opens in the file manager either way: what is in it is
        // what a person wants to see.
        if peeks && !hit.is_dir {
            peek::open(&w, at);
        } else {
            menu_act(&w, at, &hit, "open");
        }
    });
    let weak = w.as_weak();
    w.on_file_peek(move |i| {
        if let Some(w) = weak.upgrade()
            && let Ok(at) = usize::try_from(i)
        {
            past::remember(&w);
            peek::open(&w, at);
        }
    });
    let weak = w.as_weak();
    w.on_file_held(move |i| {
        if let Some(w) = weak.upgrade()
            && let Ok(at) = usize::try_from(i)
        {
            menu_sheet(&w, at);
        }
    });
    let weak = w.as_weak();
    w.on_list_moved(move |first, last| {
        if let Some(w) = weak.upgrade() {
            on_list_moved(&w, first, last);
        }
    });
    let weak = w.as_weak();
    w.on_pick_cancel(move || {
        if weak.upgrade().is_some() {
            pick::cancel();
        }
    });
    let weak = w.as_weak();
    w.on_pick_give(move || {
        if let Some(w) = weak.upgrade() {
            pick::give(&w);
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
            kept::load(&w);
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
        if w.get_asking() {
            own_answer(&w, None);
        } else if w.get_choosing() {
            book::close_choice(&w);
        } else if w.get_sheet() && w.get_sheet_back() {
            add::fields(&w);
        } else if w.get_sheet() {
            close_sheet(&w);
        } else if w.get_welcome() {
            close_welcome(&w);
        } else if w.get_page() == 3 {
            peek::back(&w);
        } else if w.get_page() == 4 {
            book::close(&w);
        } else if w.get_page() == 2 {
            if with(|s| s.files.back()) == Some(true) {
                render_files(&w);
            } else {
                close_files(&w);
            }
        } else if w.get_page() != 0 {
            w.set_page(0);
            w.invoke_focus_query();
        } else if pick::picking() {
            // Back out of a picker gives nothing: the query is not cleared
            // first, as the launcher's is.
            pick::cancel();
        } else if with(|s| !s.query.is_empty()) == Some(true) {
            // The files found for it go too, as when the query is typed away.
            set_query(&w, String::new());
        } else if w.get_past_open() {
            w.set_past_open(false);
        } else {
            return false;
        }
        with(|s| s.backed = Some(now));
        true
    });
    let weak = w.as_weak();
    w.on_pick_engine(move |i| {
        let Some(w) = weak.upgrade() else { return };
        // The last is the person's own: its address asked for first.
        if i as usize == scour_websearch::ENGINES.len() + 1 {
            let asked = with(|s| {
                let text = if s.settings.engine_url.is_empty() {
                    "https://".to_owned()
                } else {
                    s.settings.engine_url.clone()
                };
                s.asking = Some(Asking::Engine);
                (
                    s.words.get("Your own search engine"),
                    text,
                    s.words.get("Its address, with %s where the words go."),
                )
            });
            if let Some((title, text, note)) = asked {
                w.set_ask_title(title.into());
                w.set_ask_text(text.into());
                w.set_ask_note(note.into());
                w.set_asking(true);
            }
            return;
        }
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
    let weak = w.as_weak();
    w.on_pick_tap(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            s.settings.peek_on_tap = i == 0;
            s.settings.save(&s.home);
        });
        settings_page(&w);
    });
    let weak = w.as_weak();
    w.on_pick_turn(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(how) = settings::TURNS.get(usize::try_from(i).unwrap_or(0)) else {
            return;
        };
        with(|s| {
            s.settings.turn = (*how).to_owned();
            s.settings.save(&s.home);
        });
        scour_device::set_turning(how);
        settings_page(&w);
    });
    let weak = w.as_weak();
    w.on_pick_folder_strip(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            s.settings.folder_strip = i == 0;
            s.settings.save(&s.home);
        });
        settings_page(&w);
        peek_dir::sync(&w);
    });
    let weak = w.as_weak();
    w.on_pick_remember(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            match i {
                0 => {
                    s.settings.remember = true;
                    s.settings.past_auto = false;
                }
                1 => {
                    s.settings.remember = true;
                    s.settings.past_auto = true;
                }
                _ => {
                    s.settings.remember = false;
                    s.settings.past_auto = false;
                }
            }
            s.settings.save(&s.home);
        });
        if i >= 2 {
            w.set_past_open(false);
        }
        settings_page(&w);
        past::draw(&w);
    });
    let weak = w.as_weak();
    w.on_ask_ok(move |text| {
        let Some(w) = weak.upgrade() else { return };
        own_answer(&w, Some(text.to_string()));
    });
    let weak = w.as_weak();
    w.on_ask_cancel(move || {
        let Some(w) = weak.upgrade() else { return };
        own_answer(&w, None);
    });
    let weak = w.as_weak();
    w.on_pick_launch(move |row, i| {
        let Some(w) = weak.upgrade() else { return };
        if row == 4 {
            calls::chose(&w, usize::try_from(i).unwrap_or(0));
            settings_page(&w);
            return;
        }
        if row == 5 {
            texts::chose(&w, usize::try_from(i).unwrap_or(0));
            settings_page(&w);
            return;
        }
        with(|s| {
            let i = usize::try_from(i).unwrap_or(0);
            match row {
                0 => {
                    if let Some(h) = settings::APP_HISTORIES.get(i) {
                        s.settings.app_history = (*h).to_owned();
                    }
                }
                1 => s.settings.open_alone = i == 0,
                2 => s.settings.keyboard = i == 0,
                _ => s.settings.badges = i == 0,
            }
            s.settings.save(&s.home);
            // On, and not yet allowed: the system's page that allows it.
            if row == 3 && i == 0 && !s.belled {
                let _ = scour_device::ask_bells();
            }
        });
        if row == 3 {
            scour_device::want_bells();
        }
        settings_page(&w);
        show(&w);
    });
    let weak = w.as_weak();
    w.on_bring_back(move |list, i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| {
            let own = &mut s.apps.own;
            let ids = if list == 0 {
                &mut own.hidden
            } else {
                &mut own.unrecorded
            };
            if let Ok(i) = usize::try_from(i)
                && i < ids.len()
            {
                ids.remove(i);
            }
            s.apps.own.save(&s.home);
        });
        settings_page(&w);
        show(&w);
    });
    let weak = w.as_weak();
    w.on_pick_ahead(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let on = i == 0;
        with(|s| {
            s.settings.ahead = on;
            s.settings.save(&s.home);
        });
        kept::ahead(on);
        settings_page(&w);
    });
    let weak = w.as_weak();
    w.on_pick_cache(move |i| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(&mb) = kept::SIZES.get(i as usize) {
            kept::resize(&w, mb);
        }
    });
    let weak = w.as_weak();
    w.on_pick_zip_preview(move |i| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(&mb) = kept::ZIP_PREVIEW_SIZES.get(i as usize) {
            kept::set_zip_preview_max(&w, mb);
        }
    });
    let weak = w.as_weak();
    w.on_cache_clear(move || {
        if let Some(w) = weak.upgrade() {
            kept::forget(&w);
        }
    });
    let weak = w.as_weak();
    w.on_carry_write(move || {
        if let Some(w) = weak.upgrade() {
            carry_write(&w);
        }
    });
    let weak = w.as_weak();
    w.on_carry_read(move || {
        if let Some(w) = weak.upgrade() {
            carry_read(&w);
        }
    });
    let weak = w.as_weak();
    w.on_intro(move || {
        if let Some(w) = weak.upgrade() {
            open_welcome(&w);
        }
    });
    let weak = w.as_weak();
    w.on_status_tapped(move || {
        let Some(w) = weak.upgrade() else { return };
        if with(|s| s.access) == Some(false) {
            let _ = scour_device::ask_all_files();
        } else if with(|s| people::only(&s.query) && (!s.settings.contacts || !s.book.allowed))
            == Some(true)
        {
            book::switch(&w, true);
        }
    });
    let weak = w.as_weak();
    w.on_person(move |at| {
        if let Some(w) = weak.upgrade() {
            book::tap(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_person_card(move |at| {
        if let Some(w) = weak.upgrade() {
            book::open(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_chose(move |i| {
        if let Some(w) = weak.upgrade() {
            book::chose(&w, i as usize);
        }
    });
    let weak = w.as_weak();
    w.on_choose_closed(move || {
        if let Some(w) = weak.upgrade() {
            book::close_choice(&w);
        }
    });
    let weak = w.as_weak();
    w.on_person_held(move |at| {
        if let Some(w) = weak.upgrade() {
            book::held(&w, at as usize);
        }
    });
    w.on_missed_tapped(|at| calls::tap(at as usize));
    let weak = w.as_weak();
    w.on_missed_card(move |at| {
        if let Some(w) = weak.upgrade() {
            calls::card(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_missed_held(move |at| {
        if let Some(w) = weak.upgrade() {
            calls::held(&w, at as usize);
        }
    });
    w.on_texts_tapped(|at| texts::tap(at as usize));
    let weak = w.as_weak();
    w.on_texts_card(move |at| {
        if let Some(w) = weak.upgrade() {
            texts::card(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_texts_held(move |at| {
        if let Some(w) = weak.upgrade() {
            texts::held(&w, at as usize);
        }
    });
    let weak = w.as_weak();
    w.on_pick_contacts(move |i| {
        if let Some(w) = weak.upgrade() {
            book::switch(&w, i == 0);
        }
    });
    let weak = w.as_weak();
    w.on_sort(move || {
        let Some(w) = weak.upgrade() else { return };
        if w.get_only_apps() {
            with(|s| {
                let at = settings::APP_SORTS
                    .iter()
                    .position(|k| *k == s.settings.app_sort)
                    .unwrap_or(0);
                s.settings.app_sort =
                    settings::APP_SORTS[(at + 1) % settings::APP_SORTS.len()].to_owned();
                s.settings.save(&s.home);
            });
            show(&w);
            return;
        }
        with(|s| {
            let at = settings::SORTS
                .iter()
                .position(|k| *k == s.settings.sort)
                .unwrap_or(0);
            s.settings.sort = settings::SORTS[(at + 1) % settings::SORTS.len()].to_owned();
            s.settings.save(&s.home);
        });
        ask_files(&w);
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
    w.set_sheet_rows(model(Vec::new()));
    w.set_sheet_back(false);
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
    w.set_sheet_rows(model(Vec::new()));
    w.set_sheet_back(false);
    w.set_sheet(true);
}

/// The query as a capsule wrote it, searched at once; the caret at the end
/// of the field, and the keyboard up when a word is to be typed there.
fn put_query(w: &Phone, q: String, typing: bool) {
    if typing {
        w.invoke_type_query();
    }
    let (name, row) = field::split(&q);
    set_query(w, field::merged(&field::tidy(&name), row.as_ref()).0);
}

/// The query with its name field's text changed by `f`, given as laid out,
/// the content row kept.
fn on_name(q: &str, f: impl FnOnce(&str, &field::Laid) -> Option<String>) -> Option<String> {
    let (name, row) = field::split(q);
    let laid = field::lay(&name, row.is_some());
    let name = f(&name, &laid)?;
    Some(field::merged(&name, row.as_ref()).0)
}

/// The query with its content row changed by `f`, the name field kept.
fn on_row(q: &str, f: impl FnOnce(field::Row) -> Option<field::Row>) -> Option<String> {
    let (name, row) = field::split(q);
    let row = f(row.unwrap_or_default())?;
    Some(field::join(&name, Some(&row)))
}

/// The content row's button: Stop keeps what was found and asks for no
/// more, the service's own reading ending when its time runs out; Go on
/// has the service read on from where it stopped.
/// The files a reading took from the kept text and read, since `base`.
fn documents_since(base: (u64, u64)) -> (u64, u64) {
    let (kept, read) = scourd::texts_taken();
    (kept.saturating_sub(base.0), read.saturating_sub(base.1))
}

fn stop_or_go_on(w: &Phone) {
    let Some((running, stopped)) = with(|s| (s.read.running(), s.read.stage.is_some())) else {
        return;
    };
    if running {
        with(|s| {
            s.read.stopped = true;
            s.read.took = None;
            s.read.documents = Some(documents_since(s.read.base));
        });
        status_line(w);
        kept::write();
        return;
    }
    if stopped {
        with(|s| {
            s.read.stopped = false;
            s.read.took = None;
            s.read.documents = None;
            s.read.stage = Some(scour_core::ReadingStage::Running);
        });
        status_line(w);
        let weak = w.as_weak();
        std::thread::spawn(move || {
            found::read_on();
            let _ = weak.upgrade_in_event_loop(|w| ask_files(&w));
        });
    }
}

/// The query changed: drawn in its field, and searched.
fn set_query(w: &Phone, q: String) {
    // The rows move: numbers offered above one are put away.
    if w.get_choosing() {
        book::close_choice(w);
    }
    let q = field::normal(&q);
    if !q.is_empty() && w.get_past_open() {
        w.set_past_open(false);
    }
    let begun = with(|s| {
        let begun = s.query.trim().is_empty() && !q.trim().is_empty();
        s.grew = q.trim().chars().count() > s.query.trim().chars().count();
        s.query = q;
        begun && s.listed.is_none_or(|t| t.elapsed() > STALE)
    });
    if begun == Some(true) {
        list(w);
    }
    draw_field(w);
    show(w);
    ask_files(w);
    ask_suggestions(w);
}

/// The capsules and the words a laid-out query is drawn with.
fn laid_pieces(
    q: &str,
    laid: &field::Laid,
    words: &Words,
    volumes: &[scour_device::Volume],
) -> Vec<QPiece> {
    laid.pieces
        .iter()
        .map(|p| match p.tone {
            Some(tone) => {
                let look = field::look(q, p.start, p.end, words, volumes);
                QPiece {
                    cap: true,
                    tone: tone as i32,
                    icon: look.icon.into(),
                    name: look.name.into(),
                    label: look.label.into(),
                }
            }
            None => QPiece {
                label: q[p.start..p.end].into(),
                ..QPiece::default()
            },
        })
        .collect()
}

/// A remembered query as the field would draw it, every term settled: the
/// words read inside files first, each a capsule, then the filters as
/// capsules and the plain words as they are.
fn past_pieces(query: &str, words: &Words, volumes: &[scour_device::Volume]) -> Vec<QPiece> {
    let (name, row) = field::split(&field::remembered(query));
    let mut out: Vec<QPiece> = row
        .iter()
        .flat_map(|r| r.words.iter().map(String::as_str).chain([r.draft.trim()]))
        .filter(|w| !w.is_empty())
        .map(|w| QPiece {
            cap: true,
            tone: field::Tone::Reads as i32,
            icon: "read".into(),
            name: "".into(),
            label: w.into(),
        })
        .collect();
    let name = name.trim();
    if !name.is_empty() {
        let name = format!("{name} ");
        let laid = field::lay(&name, false);
        out.extend(laid_pieces(&name, &laid, words, volumes));
        let rest = laid.draft(&name).trim();
        if !rest.is_empty() {
            out.push(QPiece {
                label: rest.into(),
                ..QPiece::default()
            });
        }
    }
    out
}

/// The query laid out in its field: the capsules and words before it, the
/// filter being written, and the field's own text with the caret at its end.
fn draw_field(w: &Phone) {
    let Some((pieces, head, draft, row, inside, on)) = with(|s| {
        let (q, row) = field::split(&s.query);
        let q = &q;
        let laid = field::lay(q, row.is_some());
        let pieces = laid_pieces(q, &laid, &s.words, &s.volumes);
        let head = laid.head.map(|(a, b)| {
            let look = field::head_look(q, a, b);
            QPiece {
                cap: true,
                tone: field::head_tone(q, a, b) as i32,
                icon: look.icon.into(),
                name: look.name.into(),
                label: "".into(),
            }
        });
        let changed = s.drawn != pieces;
        if changed {
            s.drawn = pieces.clone();
        }
        let inside: Vec<QPiece> = row
            .iter()
            .flat_map(|r| &r.words)
            .map(|word| QPiece {
                cap: true,
                tone: field::Tone::Reads as i32,
                icon: "read".into(),
                name: "".into(),
                label: word.into(),
            })
            .collect();
        let inside_changed = s.drawn_inside != inside;
        if inside_changed {
            s.drawn_inside = inside.clone();
        }
        (
            changed.then_some(pieces),
            head,
            laid.draft(q).to_owned(),
            row,
            inside_changed.then_some(inside),
            !s.query.is_empty(),
        )
    }) else {
        return;
    };
    if let Some(pieces) = pieces {
        w.set_pieces(model(pieces));
    }
    w.set_writing(head.is_some());
    w.set_head(head.unwrap_or_default());
    // Set only when the query says otherwise than the field: what was typed
    // is already there. The keyboard starts over, or its word in progress
    // would take the next letter.
    let mut restart = false;
    if w.get_draft().as_str() != draft {
        w.set_draft(draft.as_str().into());
        w.invoke_caret_to(i32::try_from(draft.len()).unwrap_or(i32::MAX));
        restart = true;
    }
    w.invoke_field_end();
    w.set_query_on(on);
    w.set_inside(row.is_some());
    if let Some(inside) = inside {
        w.set_inside_pieces(model(inside));
        w.invoke_inside_end();
    }
    let words = row.map(|r| r.draft).unwrap_or_default();
    // Its own text, set back only when the query says otherwise: setting it
    // as typed would move the caret.
    if w.get_inside_draft().as_str() != words {
        w.set_inside_draft(words.as_str().into());
        w.invoke_inside_caret_to(i32::try_from(words.len()).unwrap_or(i32::MAX));
        restart = true;
    }
    if restart {
        restart_keyboard();
    }
}

/// The keyboard started over on the field, once Slint has handed it the
/// field's new text: started sooner, it takes the old word up again.
fn restart_keyboard() {
    slint::Timer::single_shot(KEYBOARD, scour_device::restart_input);
}

/// The sheet gone, and what its items and chips did forgotten.
fn close_sheet(w: &Phone) {
    w.set_sheet(false);
    w.set_sheet_rows(model(Vec::new()));
    w.set_sheet_back(false);
    with(|s| {
        s.sheet.clear();
        s.chips.clear();
        s.picks.clear();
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
    ex.on_tab_close(move |i| {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::tab_close(&mut s.files, i as usize));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_tab_reset(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::tab_reset(&mut s.files));
        render_files(&w);
    });
    let weak = w.as_weak();
    ex.on_tab_new(move || {
        let Some(w) = weak.upgrade() else { return };
        with(|s| files::tab_new(&mut s.files));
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
    if pick::picking() {
        return;
    }
    with(|s| s.listed = Some(Instant::now()));
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let (installed, roles) = apps::listed();
        let since = scour_apps::first_installed();
        let _ = weak.upgrade_in_event_loop(move |w| {
            with(|s| {
                s.apps.installed = installed;
                s.apps.roles = roles;
                s.apps.since = since;
            });
            show(&w);
        });
    });
}

fn show(w: &Phone) {
    let now = now();
    let Some((only, cells, heads, lines, file_rows, row_h, (above, everyone, people_only, named))) =
        with(|s| {
            let people = book::rows(s);
            let picking = s.pick.is_some();
            let (only, apps) = if people.2 || picking {
                (false, Vec::new())
            } else {
                s.apps.pick(
                    &s.query,
                    now,
                    &s.settings.app_sort,
                    &s.words.language(),
                    &s.settings.app_history,
                )
            };
            let heads = if only {
                s.apps.heads(&apps, &s.settings.app_sort, &s.words, now)
            } else {
                Vec::new()
            };
            let mut cells: Vec<AppCell> = apps
                .iter()
                .enumerate()
                .map(|(i, a)| s.apps.cell(i, a))
                .collect();
            if !only {
                s.apps.keep_icons_of(&apps);
            }
            // Every application a tap away from the empty query, the strip's
            // last place whether anything was started from here or not.
            if !only && !people.2 && !picking && s.query.trim().is_empty() {
                cells.push(Apps::all_cell(s.words.get("All apps")));
            }
            let suggested = if s.suggested.0 == s.query.trim() {
                s.suggested.1.clone()
            } else {
                Vec::new()
            };
            let found = apps.len() + usize::try_from(s.total).unwrap_or(usize::MAX) + people.3;
            s.rows = if people.2 || picking {
                Vec::new()
            } else {
                web::rows(&s.query, found, &s.settings, &suggested, &s.words)
            };
            // Words that name a person are not offered to the web, by a tap
            // either — a search or an address to open: what is in the address
            // book stays on the phone. A sum, a timer, a number to dial and a
            // settings page go nowhere.
            if book::quiet(s) {
                s.rows.retain(|r| !r.does.outward());
            }
            if let Some(r) = texts::line(s) {
                s.rows.push(r);
            }
            if let Some(r) = calls::line(s) {
                s.rows.push(r);
            }
            // The web's rows with the files, the answers after them: the
            // two lists draw them in this order, a tap's index across both.
            s.rows.sort_by_key(web::Row::answers);
            s.shown = apps;
            let volumes = scour_device::volumes();
            s.volumes.clone_from(&volumes);
            let file_rows = if only || people.2 { 0 } else { s.list.len() };
            let row_h = if scour_ui::lens::reads(&s.query) {
                58.0
            } else {
                40.0
            };
            (
                only,
                cells,
                heads,
                s.rows
                    .iter()
                    .map(|r| (r.answers(), r.line.clone()))
                    .collect::<Vec<_>>(),
                file_rows,
                row_h,
                people,
            )
        })
    else {
        return;
    };
    let _ = named;
    let missed = with(calls::rows).unwrap_or_default();
    w.set_missed(model(missed));
    if let Some(t) = with(|s| s.words.get("Missed calls")) {
        w.set_missed_title(t.into());
    }
    let unread = with(texts::rows).unwrap_or_default();
    w.set_texts(model(unread));
    if let Some(t) = with(|s| s.words.get("Unread messages")) {
        w.set_texts_title(t.into());
    }
    let nobody = above.is_empty() && everyone.is_empty();
    w.set_people(model(above));
    w.set_people_all(model(everyone));
    w.set_only_people(people_only);
    if let Some(t) = with(|s| s.words.get("Contacts")) {
        w.set_people_title(t.into());
    }
    w.set_only_apps(only);
    w.set_row_height(row_h);
    w.set_file_rows(i32::try_from(file_rows).unwrap_or(i32::MAX));
    if only {
        // Letters for the name order; the install order's few sections
        // need no bar.
        let by_name = with(|s| s.settings.app_sort != "installed").unwrap_or(true);
        let (rows, letters) = apps::grid(cells, &heads, by_name);
        w.set_grid(model(rows));
        w.set_letters(model(letters));
        w.set_strip(model(Vec::new()));
    } else {
        w.set_strip(model(cells));
        w.set_grid(model(Vec::new()));
        w.set_letters(model(Vec::new()));
    }
    let (answers, lines): (Vec<_>, Vec<_>) = lines.into_iter().partition(|(a, _)| *a);
    w.set_lines(model(lines.into_iter().map(|(_, l)| l).collect()));
    w.set_answers(model(answers.into_iter().map(|(_, l)| l).collect()));
    fill_capsules(w);
    reach::draw(w);
    status_line(w);
    home(w);
    if !only && nobody {
        start_alone(w);
    }
}

fn build_kept(hits: Vec<Hit>, s: &State, now: i64) -> Vec<list::Kept> {
    hits.into_iter()
        .map(|hit| {
            let mut row = found::row(&hit, &s.words, &s.volumes, now);
            if let Some(img) = s.thumbs.get(&hit.path) {
                row.thumb = img;
                row.thumbed = true;
            }
            row.chosen = pick::chosen(s, &hit);
            list::Kept { hit, row }
        })
        .collect()
}

pub(crate) fn request_thumbs(w: &Phone, wanted: Vec<(PathBuf, thumbs::From)>) {
    if wanted.is_empty() {
        return;
    }
    let weak = w.as_weak();
    thumbs::ask(wanted, move |path, picture| {
        let _ = weak.upgrade_in_event_loop(move |w| put_thumb(&w, path, picture));
    });
}

/// A row's picture, made: kept, and put in every cached row of that file.
fn put_thumb(_w: &Phone, path: PathBuf, picture: Option<scour_device::Picture>) {
    let path = path.to_string_lossy().into_owned();
    with(|s| {
        match picture {
            Some(p) => s.thumbs.put(path.clone(), thumbs::image(&p)),
            None => s.thumbs.failed(&path),
        }
        if let Some(img) = s.thumbs.get(&path) {
            s.list.put_thumb(&path, &img);
            s.peek_dir.put_thumb(&path, &img);
        }
    });
}

/// The empty query's screen: the disks and how full, over the newest files.
fn home(w: &Phone) {
    let Some((disks, heading)) = with(|s| {
        if !s.query.trim().is_empty() || !s.access {
            // Under an answer the files are a part of their own, named.
            let under = !s.list.is_empty() && answers::asked(&s.query).is_some();
            let heading = if under {
                s.words.get("Files found")
            } else {
                String::new()
            };
            return (Vec::new(), heading);
        }
        let t = &s.words;
        let mark = scour_ui::format::decimal_mark(if t.comma() { "tr" } else { "en" });
        let disks = scour_device::volumes()
            .iter()
            .filter_map(|v| {
                let space = scour_explorer::space(&v.path).ok()?;
                (space.total > 0).then(|| Disk {
                    title: t
                        .get(if v.removable { "SD card" } else { "Internal" })
                        .into(),
                    detail: t
                        .with(
                            scour_ui::weighed::DISK_SAID,
                            &[
                                ("size", &scour_ui::format::size(space.total, mark)),
                                ("free", &scour_ui::format::size(space.available, mark)),
                                ("n", &(space.used() * 100 / space.total.max(1)).to_string()),
                            ],
                        )
                        .into(),
                    fill: space.used() as f32 / space.total as f32,
                })
            })
            .collect();
        let heading = if s.list.is_empty() {
            String::new()
        } else {
            t.get("Recently changed")
        };
        (disks, heading)
    }) else {
        return;
    };
    w.set_disks(model(disks));
    w.set_heading(heading.into());
}

/// The line between the files and the query: why nothing is found, how many
/// were and how fast, how far the index is; and the order they come in.
fn status_line(w: &Phone) {
    let Some((said, warn, act, sort, button)) = with(|s| {
        let button = reading(s).map_or(0, |(_, b)| b);
        let (said, warn, act, sort) = status_words(s);
        (said, warn, act, sort, button)
    }) else {
        return;
    };
    w.set_status(said.into());
    w.set_status_warn(warn);
    w.set_status_act(act.into());
    w.set_sort_label(sort.into());
    w.set_inside_act(button);
}

/// The status line: what was found and what it cost, or how far a reading
/// inside files is; a warning; its button's word; the order's.
fn status_words(s: &State) -> (String, bool, String, String) {
    {
        let t = &s.words;
        let grouped = |n: u64| t.grouped(n);
        let (key, desc) = found::order(&s.settings.sort);
        let sort = format!(
            "{} {}",
            t.get(match key {
                scour_core::SortKey::Name => "Name",
                scour_core::SortKey::Size => "Size",
                _ => "Modified",
            }),
            if desc { "↓" } else { "↑" }
        );
        // The order is offered only over files there to put in it; its
        // place in the line stays, empty, so nothing beside it moves.
        let sort = if s.list.is_empty() {
            String::new()
        } else {
            sort
        };
        if !s.access {
            return (
                t.get("No access to files"),
                true,
                t.get("Allow"),
                String::new(),
            );
        }
        let scanning = s
            .status
            .as_ref()
            .filter(|st| st.scanning)
            .map(|st| t.with(scour_ui::SCANNING, &[("n", &grouped(st.scanned))]));
        let q = s.query.trim();
        if q.is_empty() {
            let mut parts: Vec<String> = s
                .status
                .iter()
                .map(|st| t.with("{n} in the index", &[("n", &grouped(st.entries))]))
                .collect();
            parts.extend(scanning);
            return (parts.join(" · "), false, String::new(), sort);
        }
        if people::only(q) {
            let warn = !s.settings.contacts || !s.book.allowed;
            let act = if warn {
                t.get("Turn on")
            } else {
                String::new()
            };
            return (book::status(s), warn, act, String::new());
        }
        if matches!(
            scour_ui::apps::ask_from_a_letter(q),
            scour_ui::apps::Ask::Only(_)
        ) {
            let n = t.with("{n} applications", &[("n", &grouped(s.shown.len() as u64))]);
            let order = if s.settings.app_sort == "installed" {
                format!("{} ↓", t.get("Installed"))
            } else {
                format!("{} ↑", t.get("Name"))
            };
            return (n, false, String::new(), order);
        }
        if capsules::waiting(q) {
            return (String::new(), false, String::new(), String::new());
        }
        // An answer says what it is, and the files' count when there are
        // any; no order, no time: the answer is what the screen is about.
        if let Some(asked) = answers::asked(q) {
            let mut said = t.get(asked.name());
            if !asked.alone() && s.total > 0 {
                let n = format!("{}{}", grouped(s.total), if s.capped { "+" } else { "" });
                said = format!("{said} · {}", t.with("{n} files", &[("n", &n)]));
            }
            return (said, false, String::new(), String::new());
        }
        if !s.answered {
            return (
                t.get("The service is not answering"),
                true,
                String::new(),
                String::new(),
            );
        }
        if let Some((said, _)) = reading(s) {
            let mut parts = vec![said];
            if s.total > 0 {
                let n = format!("{}{}", grouped(s.total), if s.capped { "+" } else { "" });
                parts.push(t.with("{n} found", &[("n", &n)]));
            }
            parts.extend(scanning);
            return (parts.join(" · "), false, String::new(), sort);
        }
        let mut parts = Vec::new();
        // Out long enough to say so: said in words, and nothing moves.
        if s.slow && s.pending.as_deref() == Some(q) {
            parts.push(t.get("Searching…"));
            parts.extend(scanning);
            return (parts.join(" · "), false, String::new(), sort);
        }
        let read = (s.read.query == q && s.read.stage.is_some()).then_some(&s.read);
        let whole = reach::whole(t, (s.total, s.capped), s.elsewhere);
        if s.total == 0 && !read.is_some_and(Read::running) {
            // People found above say the files' part alone.
            parts.push(whole.unwrap_or_else(|| {
                t.get(if s.book.shown.is_empty() {
                    "Nothing found"
                } else {
                    "No files"
                })
            }));
        } else if s.total > 0 {
            let n = format!("{}{}", grouped(s.total), if s.capped { "+" } else { "" });
            parts.push(t.with("{n} found", &[("n", &n)]));
            // What is left out matters more than the time, and the line is
            // short.
            if let Some(whole) = whole {
                parts.push(whole);
            } else if read.is_none() {
                let ms = format!("{:.1}", s.took_us as f64 / 1000.0);
                let ms = if t.comma() { ms.replace('.', ",") } else { ms };
                parts.push(format!("{ms} ms"));
            }
        }
        if let Some(took) = read.and_then(|r| r.took) {
            parts.push(took_said(t, took));
        }
        // What the kept text saved: files not opened again. One part, so
        // the line still fits beside the buttons on a phone.
        match read.and_then(|r| r.documents) {
            Some((0, 0)) | None => {}
            Some((kept, 0)) => {
                parts.push(t.with("{n} from the kept text", &[("n", &grouped(kept))]));
            }
            Some((0, now)) => parts.push(t.with("{n} read", &[("n", &grouped(now))])),
            Some((kept, now)) => parts.push(t.with(
                "{kept}/{all} from the kept text",
                &[("kept", &grouped(kept)), ("all", &grouped(kept + now))],
            )),
        }
        parts.extend(scanning);
        (parts.join(" · "), false, String::new(), sort)
    }
}

/// While a reading is under way, stopped or left halfway: the status
/// line's words for it, and the content row's button — 1 Stop, 2 Go on.
/// None once it has ended, or when the query reads no file's insides.
fn reading(s: &State) -> Option<(String, i32)> {
    let t = &s.words;
    let grouped = |n: u64| t.grouped(n);
    let q = s.query.trim();
    let r = &s.read;
    if !scour_ui::lens::reads(q) || r.query != q || r.stage.is_none() {
        return None;
    }
    let files = match r.of {
        Some(of) => format!("{} / {}", grouped(r.files), grouped(of.max(r.files))),
        None => grouped(r.files),
    };
    if r.running() {
        return Some((t.with("reading inside: {n} files", &[("n", &files)]), 1));
    }
    if r.stopped {
        return Some((t.with("stopped: {n} files read", &[("n", &files)]), 2));
    }
    if r.stage == Some(scour_core::ReadingStage::Paused) {
        return Some((t.with("left halfway: {n} files read", &[("n", &files)]), 2));
    }
    None
}

/// How long an ended reading took, in the status line's words.
fn took_said(t: &Words, took: Duration) -> String {
    if took < Duration::from_secs(1) {
        return format!("{} ms", took.as_millis());
    }
    let sec = format!("{:.1}", took.as_secs_f64());
    let sec = if t.comma() {
        sec.replace('.', ",")
    } else {
        sec
    };
    t.with("{n} s", &[("n", &sec)])
}

/// Every `TICK`: how far the index is, and whether access was given in the
/// meantime — then the index is walked again, as it could not be before.
/// The notifications' counts changed: read again, and the numbers on the
/// icons in sight put right where they differ, nothing else drawn again.
fn ring(w: &Phone) {
    calls::rang(w);
    texts::rang(w);
    let Some(badges) = with(|s| {
        s.apps.bells = scour_device::bells();
        s.shown.iter().map(|a| s.apps.badge(a)).collect::<Vec<_>>()
    }) else {
        return;
    };
    let put = |cells: &ModelRc<AppCell>| {
        for k in 0..cells.row_count() {
            let Some(mut c) = cells.row_data(k) else {
                continue;
            };
            let Some(b) = usize::try_from(c.at).ok().and_then(|at| badges.get(at)) else {
                continue;
            };
            if !c.all && c.badge != *b {
                c.badge = b.clone();
                cells.set_row_data(k, c);
            }
        }
    };
    put(&w.get_strip());
    let grid = w.get_grid();
    for r in 0..grid.row_count() {
        if let Some(row) = grid.row_data(r) {
            put(&row.cells);
        }
    }
}

fn tick(w: &Phone) {
    let weak = w.as_weak();
    // Never answered yet: the service is still starting. The first tick
    // came before it listened, and the newest files waited for the next one,
    // two seconds of an empty list (7 December); it is asked again soon.
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let starting = with(|s| s.status.is_none()).unwrap_or(false)
        && !ONCE.swap(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut status = found::status();
        let since = Instant::now();
        while status.is_none() && starting && since.elapsed() < STARTING {
            std::thread::sleep(Duration::from_millis(50));
            status = found::status();
        }
        if status.is_none() {
            service::again();
        }
        let access = scour_device::all_files();
        let readable = scour_device::contacts_allowed();
        let logged = scour_device::calls_allowed();
        let inbox = scour_device::texts_allowed();
        let front = scour_device::in_front();
        let belled = scour_device::bells_allowed();
        let _ = weak.upgrade_in_event_loop(move |w| {
            book::ticked(&w, readable);
            calls::ticked(&w, logged, front);
            texts::ticked(&w, inbox, front);
            let turned = with(|s| std::mem::replace(&mut s.belled, belled) != belled);
            if turned == Some(true) && w.get_page() == 1 {
                settings_page(&w);
            }
            let Some((given, moved)) = with(|s| {
                let given = access && !s.access;
                s.access = access;
                let moved = match (&s.status, &status) {
                    (Some(a), Some(b)) => a.revision != b.revision || a.scanning != b.scanning,
                    (None, Some(_)) => true,
                    _ => false,
                };
                s.status = status;
                (given, moved)
            }) else {
                return;
            };
            if given {
                std::thread::spawn(|| {
                    let _ = found::pool().call(scour_proto::Request::Rescan { path: None });
                });
                w.global::<Welcome>().set_access(true);
                if let Some(t) = with(|s| s.words.language()) {
                    welcome::fill(&w, &Words::new(&t), true);
                    book::fill(&w);
                }
            }
            if w.get_welcome() {
                let said =
                    with(|s| {
                        s.status.as_ref().map(|st| {
                            let mut said = s
                                .words
                                .with("{n} in the index", &[("n", &s.words.grouped(st.entries))]);
                            if st.scanning {
                                said.push_str(" · ");
                                said.push_str(&s.words.with(
                                    scour_ui::SCANNING,
                                    &[("n", &s.words.grouped(st.scanned))],
                                ));
                            }
                            said
                        })
                    })
                    .flatten()
                    .unwrap_or_default();
                welcome::scan_state(&w, &said);
            }
            // The newest files change as the index fills: asked again on
            // the empty query's screen, left alone under a typed one.
            // A query asked before the service answered is asked again.
            let empty = with(|s| s.query.trim().is_empty() || !s.answered) == Some(true);
            if (given || moved) && empty && w.get_page() == 0 {
                ask_files(&w);
            } else {
                status_line(&w);
            }
        });
    });
}

fn open_welcome(w: &Phone) {
    let Some((lang, access)) = with(|s| (s.words.language(), s.access)) else {
        return;
    };
    welcome::fill(w, &Words::new(&lang), access);
    book::fill(w);
    w.set_welcome(true);
    w.invoke_focus_keys();
}

/// The first screen closed: not shown at start again once access is given.
fn close_welcome(w: &Phone) {
    with(|s| {
        if s.access && !s.settings.welcomed {
            s.settings.welcomed = true;
            s.settings.save(&s.home);
        }
    });
    w.set_welcome(false);
}

fn wire_welcome(w: &Phone) {
    let c = w.global::<Welcome>();
    c.on_ask_access(|| {
        let _ = scour_device::ask_all_files();
    });
    let weak = w.as_weak();
    c.on_check(move || {
        if let Some(w) = weak.upgrade() {
            tick(&w);
        }
    });
    let weak = w.as_weak();
    c.on_try(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(Some(q)) = with(|s| welcome::example(i as usize, &s.words)) else {
            return;
        };
        close_welcome(&w);
        w.set_page(0);
        put_query(&w, format!("{q} "), false);
    });
    let weak = w.as_weak();
    c.on_close(move || {
        if let Some(w) = weak.upgrade() {
            close_welcome(&w);
            w.invoke_focus_query();
        }
    });
    let weak = w.as_weak();
    c.on_contacts(move || {
        if let Some(w) = weak.upgrade() {
            let on = with(|s| s.settings.contacts) == Some(true);
            book::switch(&w, !on);
        }
    });
}

fn wire_peek(w: &Phone) {
    let p = w.global::<Peek>();
    let weak = w.as_weak();
    p.on_back(move || {
        if let Some(w) = weak.upgrade() {
            peek::back(&w);
        }
    });
    let weak = w.as_weak();
    p.on_next(move || {
        if let Some(w) = weak.upgrade() {
            peek::step(&w, 1);
        }
    });
    let weak = w.as_weak();
    p.on_prev(move || {
        if let Some(w) = weak.upgrade() {
            peek::step(&w, -1);
        }
    });
    let weak = w.as_weak();
    p.on_act(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(Some((at, hit, id))) = with(|s| {
            let p = s.peek.as_ref()?;
            Some((p.at, p.hit.clone(), *p.acts.get(i as usize)?))
        }) else {
            return;
        };
        menu_act(&w, at, &hit, id);
    });
    let weak = w.as_weak();
    p.on_menu(move || {
        let Some(w) = weak.upgrade() else { return };
        if let Some(Some((at, hit))) = with(|s| s.peek.as_ref().map(|p| (p.at, p.hit.clone()))) {
            menu_sheet_for_hit(&w, at, hit);
        }
    });
    peek::wire(w);
}

/// A found file's menu: the desktop's table, what a phone can do of it.
fn menu_sheet(w: &Phone, at: usize) {
    if pick::picking() {
        return;
    }
    if let Some(hit) = with(|s| s.list.hit_at(at)).flatten() {
        menu_sheet_for_hit(w, at, hit);
    }
}

fn menu_sheet_for_hit(w: &Phone, at: usize, hit: Hit) {
    let sheet = with(|s| {
        let name = match scour_core::path::split_archive_member(&hit.path) {
            Some((_, inner)) => inner.rsplit('/').next().unwrap_or(inner).to_owned(),
            None => Path::new(&hit.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let items: Vec<(String, Sheet)> =
            scour_ui::menu::items_for(1, hit.is_dir, scour_ui::faces::Face::Window)
                .filter(|i| MENU.contains(&i.id))
                .map(|i| (s.words.get(i.msgid), Sheet::Menu(at, hit.clone(), i.id)))
                .collect();
        Some((name, items))
    });
    if let Some(Some((name, items))) = sheet {
        open_sheet(w, name, items);
    }
}

pub(crate) fn open_in_explorer(w: &Phone, at: &Path) {
    with(|s| files::open_at(&mut s.files, at));
    render_files(w);
    w.set_page(2);
    w.invoke_focus_keys();
}

pub(crate) fn ask_extract_dir(w: &Phone, archive: PathBuf, base: PathBuf, targets: Vec<String>) {
    let stem = archive_extract::archive_stem(&archive);
    let asked = with(|s| {
        let volumes = scour_device::volumes();
        let note = found::short(&base.to_string_lossy(), &volumes, &s.words);
        let title = s.words.get("Extract to…");
        s.asking = Some(Asking::ExtractDir {
            archive,
            base,
            targets,
        });
        (title, stem, note)
    });
    if let Some((title, text, note)) = asked {
        w.set_ask_title(title.into());
        w.set_ask_text(text.into());
        w.set_ask_note(note.into());
        w.set_asking(true);
    }
}

/// What a found file's menu item, or one of the preview's buttons, does.
fn menu_act(w: &Phone, at: usize, hit: &Hit, id: &str) {
    let is_member = scour_core::path::split_archive_member(&hit.path).is_some();
    let container = archive_extract::disk_container_path(&hit.path);
    let path = if is_member {
        PathBuf::from(&hit.path)
    } else {
        container.clone()
    };
    let folder = container
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let explorer = |w: &Phone, at: &Path| open_in_explorer(w, at);
    // Into the query, where it can be seen and taken out, the preview left.
    let term = |w: &Phone, term: String| {
        if w.get_page() == 3 {
            peek::close(w);
        }
        if let Some(q) = with(|s| scour_ui::query::toggle(&s.query, &term)) {
            put_query(w, format!("{} ", q.trim_end()), false);
        }
    };
    // A word processor's file is a zip too: only what the index calls an
    // archive is gone into.
    let archive = || {
        hit.kind == scour_core::Kind::Archive
            && scour_archive::format_of(&path).ok().flatten().is_some()
    };
    match id {
        "pick" => pick::tapped(w, at),
        "open" if !is_member && (hit.is_dir || archive()) => explorer(w, &path),
        "open" => {
            let hit_path = hit.path.clone();
            std::thread::spawn(move || {
                let target = archive_extract::staged_open_path(&hit_path);
                let _ = scour_device::open_file(&target);
            });
        }
        "open-with" => {
            let title = with(|s| s.words.get("Open with…")).unwrap_or_default();
            let hit_path = hit.path.clone();
            std::thread::spawn(move || {
                let target = archive_extract::staged_open_path(&hit_path);
                let _ = scour_device::open_with(&target, &title);
            });
        }
        "folder" => {
            if let Some((arch, inner)) = scour_core::path::split_archive_member(&hit.path) {
                let inner_dir = inner.rsplit_once('/').map_or("", |(d, _)| d);
                let target = scour_core::path::join_archive_member(arch, inner_dir);
                explorer(w, Path::new(&target));
            } else {
                explorer(w, &folder);
            }
        }
        "search-here" => {
            let scope = if !is_member && hit.is_dir {
                &path
            } else {
                &folder
            };
            term(
                w,
                scour_ui::lens::place(
                    &scour_ui::lens::terms("under:x")[0],
                    &scope.to_string_lossy(),
                ),
            );
        }
        "search-kind" => {
            if let Some(ext) = path.extension() {
                term(w, format!("ext:{}", ext.to_string_lossy().to_lowercase()));
            }
        }
        "copy-path" => {
            let _ = scour_device::copy(&hit.path);
        }
        "copy-name" => {
            if let Some(name) = path.file_name() {
                let _ = scour_device::copy(&name.to_string_lossy());
            }
        }
        "send" => {
            let hit_path = hit.path.clone();
            std::thread::spawn(move || {
                let target = archive_extract::staged_open_path(&hit_path);
                let _ = scour_device::share(std::slice::from_ref(&target));
            });
        }
        "details" => peek::open_hit(w, at, hit.clone(), false),
        "rename" if !is_member => {
            with(|s| {
                s.peek_dir.invalidate();
                files::rename_at(&mut s.files, &path);
            });
            render_files(w);
            w.set_page(2);
            w.invoke_focus_keys();
        }
        "trash" if !is_member => {
            with(|s| {
                s.peek_dir.invalidate();
                files::to_bin(&mut s.files, std::slice::from_ref(&path), &s.words);
            });
            if w.get_page() == 3 {
                peek::close(w);
            }
            ask_files(w);
        }
        _ => {}
    }
}

/// Asks the service for the query's files. The empty query asks for the
/// newest; `content:` with no word yet, or a query for the applications
/// alone, shows none at once.
fn ask_files(w: &Phone) {
    let scrolled_up = w.get_file_rows() > 0 && w.get_last_visual() + 2 < w.get_file_rows();
    let Some(asked) = with(|s| {
        s.query_gen = s.query_gen.wrapping_add(1);
        let qgen = s.query_gen;
        let q = s.query.trim().to_owned();
        if (q.is_empty() && !s.access)
            || capsules::waiting(&q)
            || people::only(&q)
            || !own::tags_asked(&q).0.is_empty()
            || matches!(
                scour_ui::apps::ask_from_a_letter(&q),
                scour_ui::apps::Ask::Only(_)
            )
            // A sum or a timer is all the answer: no file is asked for it.
            || answers::asked(&q).is_some_and(answers::Asked::alone)
        {
            s.list.clear();
            s.active_sent.clear();
            s.active_sort.clear();
            s.rewind = false;
            s.total = 0;
            s.elsewhere = None;
            s.capped = false;
            s.answered = true;
            s.pending = None;
            s.read = Read::default();
            return None;
        }
        let sent = if q.is_empty() {
            HOME.to_owned()
        } else {
            field::sendable(&q)
        };
        let sort = s.settings.sort.clone();
        let same = s.active_sent == sent && s.active_sort == sort;
        s.active_sent = sent.clone();
        s.active_sort = sort.clone();
        s.rewind = !same || !scrolled_up;
        if !same {
            s.list.reset_pages();
        }
        Some((qgen, q, sent, sort))
    }) else {
        return;
    };
    let Some((qgen, typed, sent, sort)) = asked else {
        w.set_file_rows(0);
        w.set_slot_from(0);
        show(w);
        return;
    };
    let count = with(|s| {
        s.pending = Some(typed.clone());
        s.slow = false;
        if !scour_ui::lens::reads(&typed) {
            s.read = Read::default();
            return false;
        }
        let fresh = s.read.query != typed;
        if fresh {
            s.read = Read {
                query: typed.clone(),
                base: scourd::texts_taken(),
                ..Read::default()
            };
        }
        fresh
    });
    // How many files there are to read, asked beside the search.
    if count == Some(true) {
        let weak = w.as_weak();
        let q = typed.clone();
        std::thread::spawn(move || {
            let of = found::candidates(&q);
            let _ = weak.upgrade_in_event_loop(move |w| {
                with(|s| {
                    if s.read.query == q {
                        s.read.of = of.or_else(|| s.status.as_ref().map(|st| st.entries));
                    }
                });
                status_line(&w);
            });
        });
    }
    // Said only once it has been out a moment: a quick answer would flicker.
    let weak = w.as_weak();
    let out = typed.clone();
    slint::Timer::single_shot(SLOW, move || {
        let Some(w) = weak.upgrade() else { return };
        let still = with(|s| {
            let still = s.pending.as_deref() == Some(out.as_str());
            s.slow |= still;
            still
        });
        if still == Some(true) {
            status_line(&w);
        }
    });
    ask_query(w, qgen, typed, sent, sort, Instant::now());
}

fn visible_page(w: &Phone) -> usize {
    let last = w.get_last_visual();
    if last < 0 {
        return 0;
    }
    with(|s| {
        let len = s.list.len();
        if len == 0 {
            0
        } else {
            let rank = (len - 1).saturating_sub((last as usize).min(len - 1));
            rank / list::SPAN
        }
    })
    .unwrap_or(0)
}

/// Asks the service for `sent`, the files of what was `typed`, and shows
/// them; while it reads files for a `content:` term, asks again for what it
/// has found since — until `READING` after `begun`.
fn ask_query(w: &Phone, qgen: u64, typed: String, sent: String, sort: String, begun: Instant) {
    let page = if with(|s| s.rewind) == Some(true) {
        0
    } else {
        visible_page(w)
    };
    let offset = (page * list::SPAN) as u32;
    let weak = w.as_weak();
    found::ask_page(
        sent.clone(),
        sort.clone(),
        offset,
        found::PAGE_ROWS,
        found::FIRST_CAP,
        move |answer| {
            let found::Answer {
                hits,
                total,
                capped,
                took_us,
                elsewhere,
                reading,
                files_read,
                stage,
                answered,
            } = answer;
            let _ = weak.upgrade_in_event_loop(move |w| {
                let now = now();
                let mut finished = false;
                let outcome = with(|s| {
                    if s.query_gen != qgen {
                        return None;
                    }
                    let rewinding = s.rewind;
                    let got = hits.len();
                    let kept = build_kept(hits, s, now);
                    let len =
                        list::length(total, page * list::SPAN, got, list::SPAN, s.list.served());
                    s.list.put(page, kept, len);
                    s.total = total;
                    s.capped = capped;
                    s.took_us = took_us;
                    s.elsewhere = elsewhere;
                    s.page_cost_us = took_us;
                    s.answered = answered;
                    s.pending = None;
                    s.slow = false;
                    if s.read.query == typed && !s.read.stopped {
                        s.read.files = files_read;
                        s.read.stage = stage;
                        if !reading && s.read.took.is_none() {
                            s.read.took = Some(begun.elapsed());
                            s.read.documents = Some(documents_since(s.read.base));
                            finished = true;
                        }
                    }
                    Some((rewinding, !s.read.stopped))
                })
                .flatten();
                if finished {
                    kept::write();
                }
                let Some((rewinding, asking)) = outcome else {
                    return;
                };
                if rewinding {
                    w.invoke_scroll_to_bottom();
                    if let Some(from) = with(|s| s.list.place_bottom()) {
                        w.set_slot_from(i32::try_from(from).unwrap_or(0));
                    }
                }
                show(&w);
                if rewinding {
                    w.invoke_scroll_to_bottom();
                    with(|s| s.rewind = false);
                }
                on_list_moved(&w, w.get_first_visual(), w.get_last_visual());
                if capped && !reading && rewinding {
                    ask_exact_count(&w, qgen, sent.clone());
                }
                if !asking {
                    return;
                }
                if reading && begun.elapsed() < READING {
                    let weak = w.as_weak();
                    slint::Timer::single_shot(AGAIN, move || {
                        if let Some(w) = weak.upgrade()
                            && with(|s| s.query_gen == qgen && !s.read.stopped) == Some(true)
                        {
                            ask_query(&w, qgen, typed, sent, sort, begun);
                        }
                    });
                }
            });
        },
    );
}

/// Resolves the exact total when the first page hit `FIRST_CAP`.
fn ask_exact_count(w: &Phone, qgen: u64, sent: String) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let Some((total, capped)) = found::count(&sent, list::MAX_ROWS as u32) else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |w| {
            let applied = with(|s| {
                if s.query_gen != qgen {
                    return None;
                }
                s.total = total;
                s.capped = capped;
                let len = usize::try_from(total)
                    .unwrap_or(list::MAX_ROWS)
                    .min(list::MAX_ROWS)
                    .max(s.list.held_to());
                s.list.set_total(len);
                Some(len)
            })
            .flatten();
            let Some(len) = applied else { return };
            if !w.get_only_apps() && !w.get_only_people() {
                w.set_file_rows(i32::try_from(len).unwrap_or(i32::MAX));
            }
            on_list_moved(&w, w.get_first_visual(), w.get_last_visual());
            status_line(&w);
            peek::refresh_total(&w);
        });
    });
}

/// Positions the slot pool around the visible stretch, asks for visible
/// thumbnails, and fetches the next page when scrolling nears an unloaded range.
fn on_list_moved(w: &Phone, first: i32, last: i32) {
    if first < 0 || last < 0 {
        if let Some(from) = with(|s| s.list.place(0, 0)) {
            w.set_slot_from(i32::try_from(from).unwrap_or(0));
        }
        return;
    }
    let (first_vis, last_vis) = (first as usize, last as usize);
    let step = with(|s| {
        let from = s.list.place(first_vis, last_vis);
        let wanted = if w.get_only_apps() || w.get_only_people() {
            Vec::new()
        } else {
            s.list.wanted_thumbs(first_vis, last_vis, &mut s.thumbs)
        };
        let next = if s.rewind || s.active_sent.is_empty() {
            None
        } else {
            let speculate = s.page_cost_us < list::CHEAP_US;
            let p = s.list.next_page(first_vis, last_vis, speculate);
            if let Some(page) = p {
                s.list.asking(page);
            }
            p.map(|page| {
                (
                    s.query_gen,
                    s.active_sent.clone(),
                    s.active_sort.clone(),
                    page,
                )
            })
        };
        (from, wanted, next)
    });
    let Some((from, wanted, next)) = step else {
        return;
    };
    w.set_slot_from(i32::try_from(from).unwrap_or(0));
    request_thumbs(w, wanted);
    if let Some((qgen, sent, sort, page)) = next {
        fetch_page(w, qgen, sent, sort, page, None);
    }
}

fn fetch_page(
    w: &Phone,
    qgen: u64,
    sent: String,
    sort: String,
    page: usize,
    open_rank: Option<usize>,
) {
    let weak = w.as_weak();
    let offset = (page * list::SPAN) as u32;
    found::ask_page(
        sent,
        sort,
        offset,
        found::PAGE_ROWS,
        found::FIRST_CAP,
        move |answer| {
            let _ = weak.upgrade_in_event_loop(move |w| {
                let now = now();
                let updated = with(|s| {
                    if s.query_gen != qgen {
                        return None;
                    }
                    if !answer.answered {
                        s.list.forget_asking();
                        return None;
                    }
                    s.page_cost_us = answer.took_us;
                    let got = answer.hits.len();
                    let served = s.list.served();
                    let kept = build_kept(answer.hits, s, now);
                    let counted = s.total.max(answer.total);
                    let len = list::length(counted, page * list::SPAN, got, list::SPAN, served);
                    if got < list::SPAN && got < served {
                        s.total = len as u64;
                        s.capped = false;
                    }
                    s.list.put(page, kept, len);
                    Some(len)
                })
                .flatten();
                let Some(len) = updated else { return };
                if !w.get_only_apps() && !w.get_only_people() && w.get_file_rows() != len as i32 {
                    w.set_file_rows(i32::try_from(len).unwrap_or(i32::MAX));
                    status_line(&w);
                }
                on_list_moved(&w, w.get_first_visual(), w.get_last_visual());
                if let Some(rank) = open_rank
                    && w.get_page() == 3
                {
                    peek::open(&w, rank);
                } else {
                    peek::refresh_total(&w);
                }
            });
        },
    );
}

/// Prefetches `rank`'s page if not cached, and opens it in `Peek` when `open_after` is true.
pub(crate) fn ensure_rank_page(w: &Phone, rank: usize, open_after: bool) {
    let job = with(|s| {
        if rank >= s.list.len() || s.active_sent.is_empty() {
            return None;
        }
        let page = rank / list::SPAN;
        if s.list.holds_page(page) {
            return None;
        }
        s.list.asking(page);
        Some((
            s.query_gen,
            s.active_sent.clone(),
            s.active_sort.clone(),
            page,
        ))
    })
    .flatten();
    if let Some((qgen, sent, sort, page)) = job {
        fetch_page(w, qgen, sent, sort, page, open_after.then_some(rank));
    }
}

/// Asks the engine for suggestions when they are on and the query is words
/// the web would be offered.
fn ask_suggestions(w: &Phone) {
    // Every query counts, so an older question still waiting is dropped
    // even when this one is not asked.
    let asked = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(Some((words, url))) = with(|s| {
        let words = s.query.trim().to_owned();
        let plain = s
            .rows
            .iter()
            .any(|r| matches!(r.does, Does::Search(_)) && r.line.kind == 1);
        // A person's name, number or address is never sent: the book is
        // asked first, whatever the rows say.
        if !s.settings.suggest || !plain || book::quiet(s) {
            return None;
        }
        web::suggester(&s.settings)
            .suggest(&words)
            .map(|url| (words, url))
    }) else {
        return;
    };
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

/// One application found and nothing else — no file, no row, its answer
/// in — on a query that grew: started, when the setting says so. Taking
/// letters back never starts anything.
fn start_alone(w: &Phone) {
    let go = with(|s| {
        let go = s.settings.open_alone
            && s.grew
            && s.pending.is_none()
            && s.shown.len() == 1
            && s.list.is_empty()
            // The web's rows are offered to almost any word: they are no
            // answer of the phone's.
            && s.rows.iter().all(|r| r.does.outward())
            && s.query.trim().chars().count() >= 2;
        if go {
            s.grew = false;
        }
        go
    });
    if go == Some(true) {
        start(w, 0);
    }
}

/// What the person makes of the held application: pinned, hidden, kept out
/// of the history at once; a name or tags asked for first.
fn own_act(w: &Phone, which: Sheet) {
    let Some(Some(app)) = with(|s| s.held.take().and_then(|at| s.shown.get(at).cloned())) else {
        return;
    };
    let own_name = with(|s| {
        s.apps
            .installed
            .iter()
            .find(|a| a.id == app.id)
            .map_or_else(|| app.name.clone(), |a| a.name.clone())
    })
    .unwrap_or_default();
    let asked = with(|s| {
        let own = &mut s.apps.own;
        let asked = match which {
            Sheet::Pin => {
                own::Own::flip(&mut own.pinned, &app.id);
                None
            }
            Sheet::Hide => {
                own::Own::flip(&mut own.hidden, &app.id);
                // Hidden, it is pinned no more.
                own.pinned.retain(|p| *p != app.id);
                None
            }
            Sheet::Quiet => {
                own::Own::flip(&mut own.unrecorded, &app.id);
                None
            }
            Sheet::Rename => Some((
                Asking::Rename(app.id.clone(), own_name.clone()),
                s.words.with("Name for {app}", &[("app", &own_name)]),
                app.name.clone(),
                s.words.get("Empty: its own name again."),
            )),
            Sheet::Tags => Some((
                Asking::Tags(app.id.clone()),
                s.words.with("Tags for {app}", &[("app", &app.name)]),
                s.apps
                    .own
                    .tags
                    .get(&app.id)
                    .map(|t| t.join(" "))
                    .unwrap_or_default(),
                s.words.get("Words apart; tag: finds them."),
            )),
            _ => None,
        };
        if asked.is_none() {
            s.apps.own.save(&s.home);
        }
        asked
    })
    .flatten();
    match asked {
        Some((asking, title, text, note)) => {
            with(|s| s.asking = Some(asking));
            w.set_ask_title(title.into());
            w.set_ask_text(text.into());
            w.set_ask_note(note.into());
            w.set_asking(true);
        }
        None => {
            show(w);
            settings_page(w);
        }
    }
}

/// The settings and the applications' choices written to Download.
fn carry_write(w: &Phone) {
    if !scour_device::all_files() {
        let _ = scour_device::ask_all_files();
        return;
    }
    let Some(text) = with(|s| carry::written(&s.settings, &s.apps.own)) else {
        return;
    };
    let dir = scour_device::downloads();
    let path = dir.join(carry::NAME);
    let part = dir.join(format!(".{}.part", carry::NAME));
    let done = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&part, text))
        .and_then(|()| std::fs::rename(&part, &path));
    if done.is_ok() {
        // Seen from a computer over the cable as well.
        scour_device::scanned(std::slice::from_ref(&path));
    }
    with(|s| {
        s.carried = Some(match done {
            Ok(()) => s.words.get("Written."),
            Err(_) => s.words.get("Could not be written."),
        });
    });
    settings_page(w);
}

/// The file in Download taken for the settings and the choices here.
fn carry_read(w: &Phone) {
    if !scour_device::all_files() {
        let _ = scour_device::ask_all_files();
        return;
    }
    let path = scour_device::downloads().join(carry::NAME);
    let read = std::fs::read_to_string(&path).ok();
    let taken = with(|s| {
        let (said, took) = match read.as_deref().map(|text| carry::read(text, &s.settings)) {
            // The card says so already.
            None => ("", false),
            Some(None) => ("Not a settings file of Scour's.", false),
            Some(Some((settings, own))) => {
                s.settings = settings;
                s.apps.own = own;
                s.suggested = (String::new(), Vec::new());
                s.settings.save(&s.home);
                s.apps.own.save(&s.home);
                scour_device::set_turning(&s.settings.turn);
                ("Read: the choices here are the file's.", true)
            }
        };
        s.carried = (!said.is_empty()).then(|| s.words.get(said));
        took.then_some(s.settings.ahead)
    })
    .flatten();
    settings_page(w);
    if let Some(ahead) = taken {
        kept::ahead(ahead);
        past::draw(w);
        show(w);
        // Whose files are shown is told to the service, and the list asked
        // again once it has taken it.
        reach::tell(w);
        peek_dir::sync(w);
    }
}

/// The answer to the name or tags asked for; `None` when put away.
fn own_answer(w: &Phone, answer: Option<String>) {
    w.set_asking(false);
    let Some(Some(asking)) = with(|s| s.asking.take()) else {
        return;
    };
    let engine = matches!(asking, Asking::Engine);
    if let Asking::ExtractDir {
        archive,
        base,
        targets,
    } = asking
    {
        if let Some(text) = answer {
            let trimmed = text.trim().trim_matches('/');
            let into = if trimmed.is_empty() {
                base
            } else if trimmed.starts_with('/') {
                PathBuf::from(trimmed)
            } else {
                base.join(trimmed)
            };
            let lang = with(|s| s.words.language()).unwrap_or_default();
            archive_extract::start(w, archive, into, targets, lang);
        }
        return;
    }
    if let Some(text) = answer {
        with(|s| {
            match asking {
                Asking::Rename(id, own_name) => s.apps.own.rename(&id, &text, &own_name),
                Asking::Tags(id) => s.apps.own.tag(&id, &text),
                // An address without a place for the words is not taken:
                // the engine chosen before stays.
                Asking::Engine => {
                    if web::usable(&text) {
                        s.settings.engine_url = web::tidied(&text);
                        s.settings.engine = web::CUSTOM.to_owned();
                        s.suggested = (String::new(), Vec::new());
                        s.settings.save(&s.home);
                    }
                }
                Asking::ExtractDir { .. } => {}
            }
            s.apps.own.save(&s.home);
        });
    }
    if engine {
        settings_page(w);
        show(w);
        return;
    }
    show(w);
    w.invoke_focus_query();
}

fn start(w: &Phone, at: usize) {
    let Some(Some(app)) = with(|s| s.shown.get(at).cloned()) else {
        return;
    };
    if scour_apps::start(&app).is_ok() {
        with(|s| {
            // A frozen history counts nothing more, and an app kept out of
            // it is never counted.
            if s.settings.app_history != "frozen" && !s.apps.own.is_unrecorded(&app.id) {
                s.apps.started(&app, now());
            }
            s.query.clear();
        });
        draw_field(w);
        show(w);
    }
}

fn line(w: &Phone, i: usize) {
    let Some(Some(does)) = with(|s| s.rows.get(i).map(|r| r.does.clone())) else {
        return;
    };
    let _ = match does {
        Does::Copy(text) => scour_device::copy(&text),
        Does::Open(url) => scour_device::open(&url),
        Does::Timer(seconds) => scour_device::set_timer(seconds),
        Does::Dial(number) => scour_device::dial(&number),
        Does::Calls => scour_device::open_calls(),
        Does::Texts => scour_device::open_texts(),
        // A page this phone does not have opens the settings' first.
        Does::Settings(action) => scour_device::open_settings(action)
            .or_else(|_| scour_device::open_settings("android.settings.SETTINGS")),
        Does::Search(words) => {
            if let Some(Some(url)) = with(|s| web::own_engine(&s.settings).map(str::to_owned)) {
                let _ = scour_device::open(&web::own_search(&url, &words));
                return;
            }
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

#[cfg(target_os = "android")]
fn shortcuts(app: &scour_apps::App) -> Option<Vec<scour_apps::Action>> {
    scour_apps::shortcuts(app)
}

#[cfg(target_os = "android")]
fn declares_shortcuts(app: &scour_apps::App) -> bool {
    scour_apps::declares_shortcuts(app)
}

#[cfg(not(target_os = "android"))]
fn shortcuts(app: &scour_apps::App) -> Option<Vec<scour_apps::Action>> {
    Some(app.actions.clone())
}

#[cfg(not(target_os = "android"))]
fn declares_shortcuts(_: &scour_apps::App) -> bool {
    false
}

#[cfg(not(target_os = "android"))]
fn details(_: &scour_apps::App) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "android"))]
fn uninstall(_: &scour_apps::App) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
