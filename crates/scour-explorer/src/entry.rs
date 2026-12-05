//! One row of a pane: a file or folder on disk, or a member inside an archive.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// On disk, its path; inside an archive, the archive's.
    pub path: PathBuf,
    /// Inside an archive, the member's path there.
    pub inner: Option<String>,
    pub dir: bool,
    pub link: bool,
    /// Bytes; a folder's is not counted here.
    pub size: u64,
    /// Seconds since 1970, UTC.
    pub modified: Option<i64>,
}

impl Entry {
    /// A dot file, hidden unless asked for.
    pub fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    /// The extension, lower-cased; empty for a folder or a name without one.
    pub fn ext(&self) -> String {
        if self.dir {
            return String::new();
        }
        Path::new(&self.name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }
}

/// What a folder holds, unsorted; an entry that vanished while it was read is
/// left out.
pub fn read_folder(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let Ok(own) = item.metadata() else { continue };
        let link = own.file_type().is_symlink();
        let meta = if link {
            std::fs::metadata(&path).unwrap_or(own)
        } else {
            own
        };
        out.push(Entry {
            name: item.file_name().to_string_lossy().into_owned(),
            dir: meta.is_dir(),
            link,
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64),
            inner: None,
            path,
        });
    }
    Ok(out)
}
