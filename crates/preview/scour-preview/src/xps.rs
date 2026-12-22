//! XPS and OpenXPS documents as pages: each fixed page written as an SVG by
//! `scour-xps`, in this process — no program is run, nothing need be
//! installed — and kept with the Office PDFs, so a second look is a read.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

/// Raised when what `scour-xps` writes changes, so pages written by an
/// older one are written again.
const DRAWN_BY: u64 = 1;

/// Whether `path` is named as an XPS or an OpenXPS document.
pub fn is_xps(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xps") || e.eq_ignore_ascii_case("oxps"))
}

/// The folder of `path`'s pages, `1.svg` on, written once; None for a file
/// that is no XPS, or none of whose pages could be read. One that failed is
/// not tried again while this program runs.
pub fn pages(path: &Path) -> Option<PathBuf> {
    if !is_xps(path) {
        return None;
    }
    pages_in(path, &crate::office::cache_root().join("doc-pdf"))
}

fn pages_in(path: &Path, dir: &Path) -> Option<PathBuf> {
    static FAILED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = crate::office::key_of(path, meta.len(), mtime)
        ^ DRAWN_BY.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let failed = || FAILED.lock().unwrap_or_else(|p| p.into_inner());
    if failed().contains(&key) {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    let target = dir.join(format!("{key:016x}.svgpages"));
    if target.is_dir() {
        return Some(target);
    }
    let _one = crate::office::CONVERT_LOCK
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if target.is_dir() {
        return Some(target);
    }
    // Written aside and moved when whole, as a plugin's pages are.
    let part = dir.join(format!("{key:016x}.{}.part.svgpages", std::process::id()));
    let clear = |p: &Path| {
        let _ = std::fs::remove_dir_all(p);
    };
    clear(&part);
    std::fs::create_dir_all(&part).ok()?;
    // A document no reader foresaw must not take the face down with it.
    let written = std::panic::catch_unwind(|| scour_xps::write_pages(path, &part))
        .ok()
        .flatten();
    let made = written.is_some_and(|n| n > 0) && std::fs::rename(&part, &target).is_ok();
    clear(&part);
    crate::office::prune_cache(dir);
    if !made {
        failed().insert(key);
        return None;
    }
    Some(target)
}
