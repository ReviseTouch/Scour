//! One pane: where it is, how it came there, what it shows, what is chosen.

use crate::inside::{browsable, children};
use crate::{Entry, Place, Sort, order, read_folder};
use scour_archive::Member;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Pane {
    place: Place,
    back: Vec<Place>,
    forward: Vec<Place>,
    pub sort: Sort,
    pub descending: bool,
    pub show_hidden: bool,
    entries: Vec<Entry>,
    chosen: BTreeSet<String>,
    /// Where members opened from an archive are written.
    cache: PathBuf,
    /// The last archive listed, and when it was changed then.
    listed: Option<(PathBuf, Option<std::time::SystemTime>, Vec<Member>)>,
}

/// What opening an entry did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// The pane went into it.
    Moved,
    /// A file to hand to the system: on disk, or a member written out.
    File(PathBuf),
}

impl Pane {
    /// A pane at `place`; `cache` takes what is opened out of archives.
    pub fn new(place: Place, cache: PathBuf) -> Pane {
        Pane {
            place,
            back: Vec::new(),
            forward: Vec::new(),
            sort: Sort::Name,
            descending: false,
            show_hidden: false,
            entries: Vec::new(),
            chosen: BTreeSet::new(),
            cache,
            listed: None,
        }
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    /// What it shows, as last read by [`Pane::refresh`].
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Reads the place again and sorts it.
    pub fn refresh(&mut self) -> Result<&[Entry], scour_archive::Error> {
        let mut entries = match &self.place {
            Place::Folder(dir) => read_folder(dir)?,
            Place::Archive { file, inner } => {
                let (file, inner) = (file.clone(), inner.clone());
                children(&file, self.members(&file)?, &inner)
            }
        };
        if !self.show_hidden {
            entries.retain(|e| !e.hidden());
        }
        order(&mut entries, self.sort, self.descending);
        self.chosen
            .retain(|name| entries.iter().any(|e| &e.name == name));
        self.entries = entries;
        Ok(&self.entries)
    }

    fn members(&mut self, file: &Path) -> Result<&[Member], scour_archive::Error> {
        let stamp = file.metadata().and_then(|m| m.modified()).ok();
        let fresh = matches!(&self.listed, Some((f, s, _)) if f == file && *s == stamp);
        if !fresh {
            self.listed = Some((file.to_path_buf(), stamp, scour_archive::list(file)?));
        }
        Ok(self
            .listed
            .as_ref()
            .map(|(_, _, m)| m.as_slice())
            .unwrap_or_default())
    }

    /// Goes to `place`, remembering where it was.
    pub fn go(&mut self, place: Place) -> Result<(), scour_archive::Error> {
        let was = std::mem::replace(&mut self.place, place);
        self.chosen.clear();
        if let Err(e) = self.refresh() {
            self.place = was;
            return Err(e);
        }
        self.back.push(was);
        self.forward.clear();
        Ok(())
    }

    pub fn up(&mut self) -> Result<bool, scour_archive::Error> {
        match self.place.up() {
            Some(place) => self.go(place).map(|()| true),
            None => Ok(false),
        }
    }

    pub fn back(&mut self) -> Result<bool, scour_archive::Error> {
        self.step(true)
    }

    pub fn forward(&mut self) -> Result<bool, scour_archive::Error> {
        self.step(false)
    }

    fn step(&mut self, back: bool) -> Result<bool, scour_archive::Error> {
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let Some(place) = from.pop() else {
            return Ok(false);
        };
        to.push(std::mem::replace(&mut self.place, place));
        self.chosen.clear();
        self.refresh().map(|_| true)
    }

    /// Into a folder or an archive, or the file to hand on — a member of an
    /// archive written out to the cache first.
    pub fn open(&mut self, entry: &Entry) -> Result<Opened, scour_archive::Error> {
        let place = match (&entry.inner, entry.dir) {
            (None, true) => Place::Folder(entry.path.clone()),
            (None, false) if browsable(&entry.path) => Place::Archive {
                file: entry.path.clone(),
                inner: String::new(),
            },
            (None, false) => return Ok(Opened::File(entry.path.clone())),
            (Some(inner), true) => Place::Archive {
                file: entry.path.clone(),
                inner: inner.clone(),
            },
            (Some(inner), false) => return self.write_out(entry, inner).map(Opened::File),
        };
        self.go(place).map(|()| Opened::Moved)
    }

    fn write_out(&self, entry: &Entry, inner: &str) -> Result<PathBuf, scour_archive::Error> {
        let tag = format!(
            "{:016x}",
            fnv(&format!("{}\0{inner}", entry.path.display()))
        );
        let dir = self.cache.join(tag);
        std::fs::create_dir_all(&dir)?;
        let to = dir.join(&entry.name);
        scour_archive::extract_one(&entry.path, inner, &to)?;
        Ok(to)
    }

    pub fn toggle(&mut self, name: &str) {
        if !self.chosen.remove(name) {
            self.chosen.insert(name.to_owned());
        }
    }

    pub fn choose_all(&mut self) {
        self.chosen = self.entries.iter().map(|e| e.name.clone()).collect();
    }

    pub fn clear_choice(&mut self) {
        self.chosen.clear();
    }

    /// The chosen entries, in the pane's order.
    pub fn chosen(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| self.chosen.contains(&e.name))
            .collect()
    }
}

/// FNV-1a: a short, stable name for a cache folder.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}
