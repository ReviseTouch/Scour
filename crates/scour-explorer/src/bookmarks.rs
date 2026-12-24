//! The places kept: a name and a folder, one per line of a small file.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub path: PathBuf,
}

/// The kept places, in the order they were added or moved to; saved after
/// every change, so nothing waits to be written.
#[derive(Debug)]
pub struct Bookmarks {
    file: PathBuf,
    items: Vec<Bookmark>,
}

impl Bookmarks {
    /// Reads `file`; a missing file is an empty list.
    pub fn load(file: &Path) -> io::Result<Bookmarks> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let items = text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(name, path)| Bookmark {
                name: unescape(name),
                path: PathBuf::from(unescape(path)),
            })
            .collect();
        Ok(Bookmarks {
            file: file.to_path_buf(),
            items,
        })
    }

    /// No places yet, to be saved to `file`: what is used when the file is
    /// there but cannot be read.
    pub fn empty(file: &Path) -> Bookmarks {
        Bookmarks {
            file: file.to_path_buf(),
            items: Vec::new(),
        }
    }

    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn has(&self, path: &Path) -> bool {
        self.items.iter().any(|b| b.path == path)
    }

    /// Keeps `path` under its folder's name; kept already, nothing changes.
    pub fn add(&mut self, path: &Path) -> io::Result<()> {
        if self.has(path) {
            return Ok(());
        }
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
            .into_owned();
        self.items.push(Bookmark {
            name,
            path: path.to_path_buf(),
        });
        self.save()
    }

    pub fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.items.retain(|b| b.path != path);
        self.save()
    }

    pub fn rename(&mut self, path: &Path, name: &str) -> io::Result<()> {
        if let Some(b) = self.items.iter_mut().find(|b| b.path == path) {
            b.name = name.to_owned();
        }
        self.save()
    }

    /// Moves the place at `from` to `to` in the list.
    pub fn reorder(&mut self, from: usize, to: usize) -> io::Result<()> {
        if from < self.items.len() && to < self.items.len() {
            let b = self.items.remove(from);
            self.items.insert(to, b);
        }
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let text: String = self
            .items
            .iter()
            .map(|b| {
                format!(
                    "{}\t{}\n",
                    escape(&b.name),
                    escape(&b.path.to_string_lossy())
                )
            })
            .collect();
        write_whole(&self.file, text.as_bytes())
    }
}

/// Written beside, then renamed over: a reader sees the old file or the new.
pub(crate) fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = file.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)
}

/// A tab, a line break and the backslash itself, kept off the line.
pub(crate) fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

pub(crate) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
