//! Scour's own bin: what is deleted goes into a folder, with a line saying
//! where it came from, and comes back to the same place. Android has a bin
//! only for photos and videos; this one takes anything.

use crate::bookmarks::{escape, unescape, write_whole};
use crate::work::{free, relocate, tally};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binned {
    pub id: String,
    pub from: PathBuf,
    /// When it was binned, seconds since 1970.
    pub when: i64,
    pub bytes: u64,
    pub dir: bool,
}

impl Binned {
    pub fn name(&self) -> String {
        self.from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// The bin at `root`: `root/files/<id>` holds each thing, `root/index` the
/// lines. The line is written before the thing moves, so a line whose file is
/// gone is a move that never happened, and is dropped when read.
#[derive(Debug)]
pub struct Bin {
    root: PathBuf,
    items: Vec<Binned>,
}

impl Bin {
    pub fn open(root: &Path) -> io::Result<Bin> {
        std::fs::create_dir_all(root.join("files"))?;
        let text = match std::fs::read_to_string(root.join("index")) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let mut bin = Bin {
            root: root.to_path_buf(),
            items: text.lines().filter_map(parse).collect(),
        };
        let before = bin.items.len();
        bin.items
            .retain(|b| std::fs::symlink_metadata(bin.root.join("files").join(&b.id)).is_ok());
        if bin.items.len() != before {
            bin.save()?;
        }
        Ok(bin)
    }

    /// Newest last.
    pub fn items(&self) -> &[Binned] {
        &self.items
    }

    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|b| b.bytes).sum()
    }

    /// Bins `path`.
    pub fn put(&mut self, path: &Path) -> io::Result<Binned> {
        let meta = std::fs::symlink_metadata(path)?;
        let from = std::path::absolute(path)?;
        let when = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut id = format!("{}-{}", when.as_secs(), when.subsec_nanos());
        while self.items.iter().any(|b| b.id == id) || self.held(&id).exists() {
            id.push('x');
        }
        let binned = Binned {
            id,
            from,
            when: when.as_secs() as i64,
            bytes: if meta.is_dir() {
                tally(path).1
            } else {
                meta.len()
            },
            dir: meta.is_dir(),
        };
        self.items.push(binned.clone());
        self.save()?;
        if let Err(e) = relocate(path, &self.held(&binned.id)) {
            self.items.pop();
            self.save()?;
            return Err(e);
        }
        Ok(binned)
    }

    /// Back where it came from — as `name (2)` if that name was taken since —
    /// its folder made again if it is gone. Where it landed.
    pub fn restore(&mut self, id: &str) -> io::Result<PathBuf> {
        let at = self
            .items
            .iter()
            .position(|b| b.id == id)
            .ok_or(io::ErrorKind::NotFound)?;
        let from = self.items[at].from.clone();
        if let Some(dir) = from.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let to = if std::fs::symlink_metadata(&from).is_ok() {
            free(&from)
        } else {
            from
        };
        relocate(&self.held(id), &to)?;
        self.items.remove(at);
        self.save()?;
        Ok(to)
    }

    /// Deletes one thing in the bin for good.
    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let at = self
            .items
            .iter()
            .position(|b| b.id == id)
            .ok_or(io::ErrorKind::NotFound)?;
        gone(&self.held(id))?;
        self.items.remove(at);
        self.save()
    }

    /// Deletes for good what was binned before `before`; how many.
    pub fn empty(&mut self, before: i64) -> io::Result<usize> {
        let old: Vec<String> = self
            .items
            .iter()
            .filter(|b| b.when < before)
            .map(|b| b.id.clone())
            .collect();
        for id in &old {
            gone(&self.held(id))?;
            self.items.retain(|b| &b.id != id);
            self.save()?;
        }
        Ok(old.len())
    }

    fn held(&self, id: &str) -> PathBuf {
        self.root.join("files").join(id)
    }

    fn save(&self) -> io::Result<()> {
        let text: String = self
            .items
            .iter()
            .map(|b| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    b.id,
                    b.when,
                    b.bytes,
                    if b.dir { "d" } else { "f" },
                    escape(&b.from.to_string_lossy())
                )
            })
            .collect();
        write_whole(&self.root.join("index"), text.as_bytes())
    }
}

fn parse(line: &str) -> Option<Binned> {
    let mut parts = line.splitn(5, '\t');
    Some(Binned {
        id: parts.next()?.to_owned(),
        when: parts.next()?.parse().ok()?,
        bytes: parts.next()?.parse().ok()?,
        dir: parts.next()? == "d",
        from: PathBuf::from(unescape(parts.next()?)),
    })
}

fn gone(path: &Path) -> io::Result<()> {
    let done = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match done {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
