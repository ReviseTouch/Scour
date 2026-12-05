//! What was started from Scour, how often and when: what puts an application
//! a person uses above one they do not, and a program file that ran once,
//! unchanged since, above the question of whether to run it.
//!
//! One line each, `count  last  size  modified  id`, tab-separated, the id
//! last since a path may hold anything else. Read whole and written whole,
//! through a file beside it renamed over it: a face that dies mid-write
//! leaves the old one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One application's starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Run {
    pub count: u32,
    /// Seconds since 1970.
    pub last: i64,
    /// The program file's size and modification time when it was last
    /// started; zero for an installed application.
    pub size: u64,
    pub modified: i64,
}

/// Every start, as one file holds them.
#[derive(Debug, Clone, Default)]
pub struct Runs {
    at: PathBuf,
    by_id: BTreeMap<String, Run>,
}

impl Runs {
    /// What the file says; nothing when it is not there or cannot be read.
    pub fn open(at: &Path) -> Runs {
        let by_id = std::fs::read_to_string(at)
            .map(|t| parse(&t))
            .unwrap_or_default();
        Runs {
            at: at.to_path_buf(),
            by_id,
        }
    }

    pub fn get(&self, id: &str) -> Option<Run> {
        self.by_id.get(id).copied()
    }

    /// Every id with its starts.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Run)> {
        self.by_id.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// One more start of `id`, now. A program file is given with its size and
    /// modification time; the file is read again first, so a start counted by
    /// another face meanwhile is not lost.
    pub fn record(&mut self, id: &str, file: Option<(u64, i64)>, now: i64) -> std::io::Result<()> {
        if let Ok(text) = std::fs::read_to_string(&self.at) {
            self.by_id = parse(&text);
        }
        let run = self.by_id.entry(id.to_owned()).or_default();
        run.count = run.count.saturating_add(1);
        run.last = now;
        if let Some((size, modified)) = file {
            run.size = size;
            run.modified = modified;
        }
        self.write()
    }

    /// A program file started before and not changed since: started again
    /// without asking. A file replaced in between is asked about again.
    pub fn trusted(&self, path: &Path) -> bool {
        let Some(run) = self.get(&path.to_string_lossy()) else {
            return false;
        };
        let Some((size, modified)) = stamp(path) else {
            return false;
        };
        run.count > 0 && run.size == size && run.modified == modified
    }

    fn write(&self) -> std::io::Result<()> {
        if let Some(dir) = self.at.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = String::new();
        for (id, r) in &self.by_id {
            if id.contains(['\n', '\r']) {
                continue;
            }
            text.push_str(&format!(
                "{}\t{}\t{}\t{}\t{id}\n",
                r.count, r.last, r.size, r.modified
            ));
        }
        let fresh = self.at.with_extension("tmp");
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, &self.at)
    }
}

/// A file's size and modification time, in seconds: what says it is the
/// one that ran.
pub fn stamp(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some((meta.len(), modified))
}

fn parse(text: &str) -> BTreeMap<String, Run> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let run = Run {
                count: f.next()?.parse().ok()?,
                last: f.next()?.parse().ok()?,
                size: f.next()?.parse().ok()?,
                modified: f.next()?.parse().ok()?,
            };
            let id = f.next().filter(|id| !id.is_empty())?;
            Some((id.to_owned(), run))
        })
        .collect()
}
