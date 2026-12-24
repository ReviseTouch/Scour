//! An archive's folders read as folders: one level of its members at a time,
//! the folders a zip names only through its files' paths made up.

use crate::Entry;
use scour_archive::Member;
use std::collections::BTreeMap;
use std::path::Path;

/// The extensions a pane walks into rather than hands to an app: `docx` and
/// `epub` are zips too, and are opened as documents unless walked explicitly.
const WALKED: &[&str] = &[
    "zip", "7z", "rar", "tar", "tgz", "tbz2", "txz", "tlz", "taz", "tzst", "gz", "bz2", "xz",
    "zst", "jar", "war", "ear", "whl", "nupkg", "vsix", "xpi", "crx", "oxt", "aab", "ipa", "pk3",
    "pk4", "love", "mcaddon", "mcpack", "mcworld", "cbz", "cbr", "cb7", "cbt",
];

/// Whether opening `path` walks into it.
pub fn browsable(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| WALKED.iter().any(|w| e.eq_ignore_ascii_case(w)))
}

/// The members directly under `inner` (`""` for the top), as entries.
pub fn children(archive: &Path, members: &[Member], inner: &str) -> Vec<Entry> {
    let prefix = if inner.is_empty() {
        String::new()
    } else {
        format!("{inner}/")
    };
    let mut found: BTreeMap<String, Entry> = BTreeMap::new();
    for m in members {
        let Some(rest) = m.path.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let (name, deeper) = match rest.split_once('/') {
            Some((name, _)) => (name, true),
            None => (rest, false),
        };
        let dir = deeper || m.dir;
        let entry = found.entry(name.to_owned()).or_insert_with(|| Entry {
            name: name.to_owned(),
            path: archive.to_path_buf(),
            inner: Some(format!("{prefix}{name}")),
            dir,
            link: false,
            size: 0,
            modified: None,
        });
        entry.dir |= dir;
        if !deeper {
            entry.size = if m.dir { 0 } else { m.size };
            entry.modified = m.modified;
        }
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(path: &str, dir: bool, size: u64) -> Member {
        Member {
            path: path.into(),
            dir,
            size,
            packed: None,
            modified: None,
            encrypted: false,
        }
    }

    #[test]
    fn folders_named_only_by_their_files_still_show() {
        let members = [
            m("a/b/c.txt", false, 3),
            m("a/d.txt", false, 4),
            m("e", true, 0),
        ];
        let top = children(Path::new("x.zip"), &members, "");
        let names: Vec<_> = top.iter().map(|e| (e.name.as_str(), e.dir)).collect();
        assert_eq!(names, [("a", true), ("e", true)]);
        let a = children(Path::new("x.zip"), &members, "a");
        let names: Vec<_> = a.iter().map(|e| (e.name.as_str(), e.dir, e.size)).collect();
        assert_eq!(names, [("b", true, 0), ("d.txt", false, 4)]);
        assert_eq!(a[1].inner.as_deref(), Some("a/d.txt"));
    }
}
