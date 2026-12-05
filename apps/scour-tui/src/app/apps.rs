//! The applications above the files: the system's list read off the drawing
//! thread, laid out by `scour_ui::apps` as the window and the page lay them
//! out. The arrows walk them before the rows; Enter starts the one marked.
//!
//! A program file is the one thing this face starts that is not the system's
//! own, and only one that ran before and has not changed since: a question
//! about running a file is the window's and the page's, which can ask it.

use super::*;
use scour_apps::{Freshness, From, Runs};
use scour_ui::apps::{ABOVE, Ask, Named, ask, order};
use std::sync::{Arc, Mutex};

/// At most this many lines above the rows, `app:` too: a terminal has fewer
/// rows to give than a window.
pub const MOST: usize = 8;

type Landed = Arc<Mutex<Option<(Vec<scour_apps::App>, Freshness)>>>;

#[derive(Default)]
pub struct Apps {
    landed: Landed,
    installed: Vec<scour_apps::App>,
    read: Option<Freshness>,
    reading: bool,
    /// Told when a reading lands, so the loop lays the lines out again.
    nudge: Option<Arc<dyn Fn() + Send + Sync>>,
    /// What the query names, and the line beside each.
    pub shown: Vec<scour_apps::App>,
    pub about: Vec<String>,
    /// The one Enter starts; `None` while the cursor is in the rows.
    pub sel: Option<usize>,
    /// The list's room before these lines took theirs.
    pub(crate) base_room: usize,
    /// The last press on one, for a second within the double-click time.
    pub(crate) clicked: Option<(usize, std::time::Instant)>,
}

impl Apps {
    /// Who to tell when a reading lands.
    pub fn nudge_with(&mut self, nudge: Arc<dyn Fn() + Send + Sync>) {
        self.nudge = Some(nudge);
    }

    /// Read the system's list off this thread.
    pub fn read(&mut self) {
        if self.reading {
            return;
        }
        self.reading = true;
        let landed = Arc::clone(&self.landed);
        let nudge = self.nudge.clone();
        std::thread::spawn(move || {
            let fresh = Freshness::now();
            let apps = scour_apps::installed();
            if let Ok(mut slot) = landed.lock() {
                *slot = Some((apps, fresh));
            }
            if let Some(nudge) = nudge {
                nudge();
            }
        });
    }

    /// Read it now, on this thread: a picture taken once has no loop to wait.
    pub fn read_now(&mut self) {
        let fresh = Freshness::now();
        self.installed = scour_apps::installed();
        self.read = Some(fresh);
    }

    fn take(&mut self) {
        if let Some((apps, fresh)) = self.landed.lock().ok().and_then(|mut s| s.take()) {
            self.installed = apps;
            self.read = Some(fresh);
            self.reading = false;
        }
    }

    /// The lines they take above the heading.
    pub fn high(&self) -> u16 {
        self.shown.len() as u16
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl App {
    /// The query changed, or the system's list landed: the applications it
    /// names, laid out again. What the list's new room asks for comes back.
    pub fn apps_follow(&mut self) -> Want {
        self.apps.take();
        let (words, limit) = match ask(&self.query) {
            Ask::No => (Vec::new(), 0),
            Ask::Above(words) => (words, ABOVE),
            Ask::Only(words) => (words, MOST),
        };
        if limit > 0 && !self.apps.reading && self.apps.read.as_ref().is_none_or(Freshness::stale) {
            self.apps.read();
        }
        let mut shown = Vec::new();
        if limit > 0 {
            let runs = Runs::open(&scour_config::runs_path());
            let files: Vec<scour_apps::App> = runs
                .iter()
                .filter(|(id, _)| std::path::Path::new(id).is_absolute())
                .filter_map(|(id, _)| scour_apps::portable(std::path::Path::new(id)))
                .collect();
            let pool: Vec<&scour_apps::App> = self.apps.installed.iter().chain(files.iter()).collect();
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
            shown = order(&words, &named, now(), limit)
                .into_iter()
                .map(|i| pool[i].clone())
                .collect();
        }
        self.apps.about = shown
            .iter()
            .map(|a| {
                let folder = (a.from == From::Portable)
                    .then(|| a.path.parent().map(|d| d.to_string_lossy().into_owned()))
                    .flatten();
                scour_ui::apps::about(
                    &a.generic,
                    &self.say(a.from.msgid()),
                    a.from == From::Installed,
                    folder.as_deref(),
                )
            })
            .collect();
        let before = self.apps.high();
        self.apps.sel = (!shown.is_empty()).then_some(0);
        self.apps.shown = shown;
        self.dirty = true;
        if self.apps.high() == before {
            return Want::Nothing;
        }
        // The room the list had before any of these took theirs.
        if self.apps.base_room == 0 {
            self.apps.base_room = self.room + before as usize;
        }
        self.resized(self.apps.base_room)
    }

    /// One step through the applications; off the last one, into the rows.
    pub fn apps_walk(&mut self, by: isize) -> Want {
        let Some(at) = self.apps.sel else {
            return Want::Nothing;
        };
        let last = self.apps.shown.len().saturating_sub(1);
        self.dirty = true;
        if by > 0 && at >= last {
            if self.pages.total() == 0 {
                return Want::Nothing;
            }
            self.apps.sel = None;
            return self.go(0);
        }
        self.apps.sel = Some(at.saturating_add_signed(by).min(last));
        Want::Nothing
    }

    /// Up off the top row: onto the last application, when there are any.
    pub fn apps_from_rows(&mut self) -> bool {
        if self.apps.sel.is_none() && self.cursor == 0 && !self.apps.shown.is_empty() {
            self.apps.sel = Some(self.apps.shown.len() - 1);
            self.dirty = true;
            return true;
        }
        false
    }

    /// Start the marked one, or show where it lives.
    pub fn apps_start(&mut self, folder: bool) -> Want {
        let Some(app) = self.apps.sel.and_then(|i| self.apps.shown.get(i)).cloned() else {
            return Want::Nothing;
        };
        self.dirty = true;
        let runs = Runs::open(&scour_config::runs_path());
        if folder || (app.from == From::Portable && !runs.trusted(&app.path)) {
            scour_openers::reveal(&[app.path.as_path()]);
            if !folder {
                self.note = self
                    .say("{name} is a program: shown in its folder, not run")
                    .replace("{name}", &app.name);
            }
            return Want::Nothing;
        }
        self.note = match scour_apps::start(&app) {
            Ok(()) => {
                let file = (app.from == From::Portable)
                    .then(|| scour_apps::stamp(&app.path))
                    .flatten();
                let mut runs = runs;
                let _ = runs.record(&app.id, file, now());
                self.say("Started {name}").replace("{name}", &app.name)
            }
            Err(e) => self
                .say("could not start {name}: {why}")
                .replace("{name}", &app.name)
                .replace("{why}", &e.to_string()),
        };
        Want::Nothing
    }
}
