//! Where a pane is: a folder on disk, or a folder inside an archive.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Folder(PathBuf),
    /// `inner` is the folder's path inside the archive, `""` for its top.
    Archive {
        file: PathBuf,
        inner: String,
    },
}

impl Place {
    /// One level up: out of an archive's top to the folder holding it; `None`
    /// at the root.
    pub fn up(&self) -> Option<Place> {
        match self {
            Place::Folder(dir) => dir.parent().map(|p| Place::Folder(p.to_path_buf())),
            Place::Archive { file, inner } if inner.is_empty() => {
                file.parent().map(|p| Place::Folder(p.to_path_buf()))
            }
            Place::Archive { file, inner } => Some(Place::Archive {
                file: file.clone(),
                inner: inner
                    .rsplit_once('/')
                    .map_or("", |(head, _)| head)
                    .to_owned(),
            }),
        }
    }

    /// The folder on disk it is in or under: an archive's own folder.
    pub fn disk(&self) -> &Path {
        match self {
            Place::Folder(dir) => dir,
            Place::Archive { file, .. } => file.parent().unwrap_or(file),
        }
    }

    /// The path as a person reads it: `…/a.zip/inside/folder` for an archive.
    pub fn shown(&self) -> String {
        match self {
            Place::Folder(dir) => dir.to_string_lossy().into_owned(),
            Place::Archive { file, inner } if inner.is_empty() => {
                file.to_string_lossy().into_owned()
            }
            Place::Archive { file, inner } => format!("{}/{inner}", file.to_string_lossy()),
        }
    }

    /// Writable on disk: not inside an archive.
    pub fn on_disk(&self) -> bool {
        matches!(self, Place::Folder(_))
    }
}
