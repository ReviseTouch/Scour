//! `content:` and grep: the files a query names, read on a thread of their own.

use super::*;
use scour_core::Result;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// How a query is read, which a person chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    /// A letter and the same letter with a mark are different letters.
    pub exact_accents: bool,
    pub typos: Typos,
    /// A misspelling forgiven only past a word's first four letters: a longer
    /// word then never finds more than a shorter one.
    pub strict_typos: bool,
    /// Only somebody's own files, unless the query says otherwise.
    pub own_only: bool,
}

impl Reading {
    pub(super) fn bits(self) -> u8 {
        u8::from(self.exact_accents)
            | (self.typos as u8) << 1
            | u8::from(self.strict_typos) << 3
            | u8::from(self.own_only) << 4
    }

    pub(super) fn of(bits: u8) -> Reading {
        Reading {
            exact_accents: bits & 1 != 0,
            typos: match bits >> 1 & 3 {
                0 => Typos::Off,
                1 => Typos::Suggest,
                _ => Typos::Always,
            },
            strict_typos: bits & 8 != 0,
            own_only: bits & 16 != 0,
        }
    }
}

impl Engine {
    /// Read every query's words this way from now on, and tell whoever is
    /// waiting that a search run again could answer differently.
    pub fn set_reading(&self, reading: Reading) {
        if self.shared.read_as.swap(reading.bits(), Ordering::Relaxed) != reading.bits() {
            *self.shared.similar.lock() = None;
            *self.shared.elsewhere.lock() = None;
            self.shared.touched_now();
        }
    }

    /// The identity every thread that reads file contents takes first: a
    /// service reads as the person it serves. See [`scour_grep::Enter`].
    pub fn read_files_as(&self, enter: scour_grep::Enter) {
        *self.shared.enter.write() = Some(enter);
    }

    /// Run `read` on a thread that is the person asking, and tell it whether
    /// that could be arranged: where it could not, no file is to be opened.
    pub(super) fn as_asker<T: Send>(&self, read: impl FnOnce(bool) -> T + Send) -> T {
        let enter = self.shared.enter.read().clone();
        std::thread::scope(|s| {
            s.spawn(|| {
                // Held until the thread ends: the reading is the asker's.
                let held = enter.as_ref().map(|enter| enter());
                read(!matches!(held, Some(Err(()))))
            })
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    /// How long since a question last read the index: what "nobody is using
    /// it" means to work that waits for that.
    pub fn idle_for(&self) -> std::time::Duration {
        self.shared.last_read.lock().elapsed()
    }

    /// Documents no reader in `scour-grep` opens go to `texts`, which may keep
    /// their words. Without it they are counted, not read.
    pub fn read_documents_with(&self, texts: Arc<dyn scour_grep::Texts>) {
        *self.shared.texts.write() = Some(texts);
    }

    /// Persist opened `.zip` Central Directories at `file` (`zip-dirs.zst`).
    pub fn cache_zips_in(&self, file: std::path::PathBuf) {
        self.shared.zips.attach(file);
    }

    /// Files larger than `bytes` are not read for their words, by `content:`
    /// nor by a grep that leaves the bound to the service (`max_size` zero).
    pub fn read_files_up_to(&self, bytes: u64) {
        self.shared.largest_read.store(bytes, Ordering::Relaxed);
    }

    /// Databases larger than `bytes` are not read for their words, when a
    /// grep asks for databases and leaves the bound to the service.
    pub fn read_databases_up_to(&self, bytes: u64) {
        self.shared.largest_database.store(bytes, Ordering::Relaxed);
    }

    /// The reading of a `content:` query goes on from where it stopped, or
    /// begins again: every face waiting is told to ask once more.
    pub fn reread(&self, from_start: bool) {
        if self.shared.contents.again(from_start) {
            self.shared.touched();
        }
    }

    /// What a reading of file contents borrows from here.
    pub(super) fn lent(&self) -> crate::content::Lent {
        let shared = Arc::clone(&self.shared);
        crate::content::Lent {
            index: Arc::clone(&self.shared.index),
            zips: Arc::clone(&self.shared.zips),
            roots: self.roots(),
            enter: self.shared.enter.read().clone(),
            texts: self.shared.texts.read().clone(),
            max_size: self.shared.largest_read.load(Ordering::Relaxed),
            revision: self.shared.revision.load(Ordering::Acquire),
            touched: Arc::new(move || shared.touched()),
        }
    }

    pub(super) fn roots(&self) -> Vec<String> {
        self.shared
            .sources
            .iter()
            .flat_map(|source| source.describe().roots)
            .collect()
    }

    /// Which of the files a query names hold a pattern, read now and newest
    /// first. `enter` is what each reading thread does first: see
    /// [`scour_grep::Enter`].
    pub fn grep(
        &self,
        query: &str,
        ask: &crate::GrepAsk,
        enter: Option<scour_grep::Enter>,
    ) -> Result<crate::Grepped> {
        if !ask.background {
            self.shared.reading();
        }
        let (index, roots) = (self.shared.index.as_ref(), self.roots());
        // What reads the rest of the query reads this one too, `content:` aside.
        let ast = crate::content::without(self.shared.ast(query));
        let texts = self.shared.texts.read().clone();
        let mut ask = ask.clone();
        if ask.max_size == 0 {
            ask.max_size = self.shared.largest_read.load(Ordering::Relaxed);
        }
        if ask.database_max_size == 0 {
            ask.database_max_size = self.shared.largest_database.load(Ordering::Relaxed);
        }
        if let Some(only) = ast.in_zip_mode() {
            let disk = if only {
                crate::Grepped::default()
            } else {
                let mut disk_ast = ast.without_in_zip();
                disk_ast.groups.push(scour_core::Group {
                    alts: vec![(true, scour_core::Match::Ext(vec!["zip".into()]))],
                });
                crate::grep::run(
                    index,
                    &roots,
                    disk_ast,
                    CANDIDATES,
                    &ask,
                    enter.clone(),
                    texts.clone(),
                )?
            };
            return crate::zips::grep_members(
                index,
                &roots,
                &self.shared.zips,
                &ast,
                only,
                &ask,
                enter,
                texts,
                disk,
            );
        }
        let mut plain_ast = ast;
        if !ask.binary {
            plain_ast.groups.push(scour_core::Group {
                alts: vec![(true, scour_core::Match::Ext(vec!["zip".into()]))],
            });
        }
        crate::grep::run(index, &roots, plain_ast, CANDIDATES, &ask, enter, texts)
    }
}
