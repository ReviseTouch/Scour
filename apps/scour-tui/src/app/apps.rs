//! The applications above the files: the system's list read off the drawing
//! thread, laid out by `scour_ui::apps` as the window and the page lay them
//! out. The arrows walk them before the rows; Enter starts the one marked.
//! Under `app:` they are all the face draws, the program files the query's
//! first page holds among them.
//!
//! A program file is the one thing this face starts that is not the system's
//! own, and only one that ran before and has not changed since: a question
//! about running a file is the window's and the page's, which can ask it.

use super::*;
use scour_apps::{Freshness, From, Runs};
use scour_ui::apps::{ABOVE, Ask, Named, ONLY, ask_with, order};
use std::sync::{Arc, Mutex};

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
    /// Where each lives: the program it starts, or its entry.
    pub places: Vec<String>,
    /// The one Enter starts; `None` while the cursor is in the rows.
    pub sel: Option<usize>,
    /// `app:`: they alone are drawn, where the heading and the rows were.
    pub alone: bool,
    /// The program files the query's first page held, under `app:`.
    pub found: Vec<std::path::PathBuf>,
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
    /// Whether the rail is drawn in a terminal this wide. Not under `app:`:
    /// it counts the files, which are not shown there.
    pub fn rail_drawn(&self, width: u16) -> bool {
        width >= 100 && self.rail && !(self.apps.alone && !self.reporting)
    }

    /// The query changed, or the system's list landed: the applications it
    /// names, laid out again. What the list's new room asks for comes back.
    pub fn apps_follow(&mut self) -> Want {
        self.apps.take();
        // Under `app:`, as many as the heading's line and the rows' hold.
        let space = if self.apps.base_room > 0 {
            self.apps.base_room
        } else {
            self.room + self.apps.high() as usize
        } + 1;
        let (words, limit, alone) = match ask_with(&self.query, !self.apps_above_off) {
            Ask::No => (Vec::new(), 0, false),
            Ask::Above(words) => (words, ABOVE, false),
            Ask::Only(words) => (words, ONLY.min(space), true),
        };
        if !alone {
            self.apps.found.clear();
        }
        self.apps.alone = alone;
        if limit > 0 && !self.apps.reading && self.apps.read.as_ref().is_none_or(Freshness::stale) {
            self.apps.read();
        }
        let mut shown = Vec::new();
        if limit > 0 {
            let runs = Runs::open(&scour_config::runs_path());
            let ran = runs
                .iter()
                .map(|(id, _)| std::path::PathBuf::from(id))
                .filter(|p| p.is_absolute());
            let files = scour_apps::program_files(
                &self.apps.installed,
                ran.chain(self.apps.found.iter().cloned()),
            );
            let pool: Vec<&scour_apps::App> =
                self.apps.installed.iter().chain(files.iter()).collect();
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
        // Where each lives is a column of its own.
        self.apps.about = shown
            .iter()
            .map(|a| {
                scour_ui::apps::about(
                    &a.generic,
                    &self.say(a.from.msgid()),
                    a.from == From::Installed,
                    None,
                )
            })
            .collect();
        self.apps.places = shown
            .iter()
            .map(|a| a.place().to_string_lossy().into_owned())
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
            // Under `app:` the rows are there, only not drawn.
            if self.pages.total() == 0 || self.apps.alone {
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
