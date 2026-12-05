//! How full a disk is, and which folders fill it.

use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    /// What this app may still write; on Android, less than what is free.
    pub available: u64,
    pub free: u64,
}

impl Space {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

/// The disk holding `path`.
#[cfg(unix)]
pub fn space(path: &Path) -> io::Result<Space> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: `c` is a NUL-terminated path and `stat` a zeroed struct statvfs
    // owned here, which statvfs only writes into.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let unit = stat.f_frsize as u64;
    Ok(Space {
        total: stat.f_blocks as u64 * unit,
        available: stat.f_bavail as u64 * unit,
        free: stat.f_bfree as u64 * unit,
    })
}

#[cfg(not(unix))]
pub fn space(_: &Path) -> io::Result<Space> {
    Err(io::ErrorKind::Unsupported.into())
}

/// One thing directly in the folder weighed, with all it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weight {
    pub name: String,
    pub dir: bool,
    pub bytes: u64,
    pub files: u64,
}

/// What each thing directly in `dir` weighs, heaviest first. Links are not
/// followed and other disks mounted inside are not entered. `go_on` hears the
/// files counted so far now and then; `false` stops, and the weights are then
/// short — the second value says whether they are whole.
pub fn weigh(dir: &Path, go_on: &mut dyn FnMut(u64) -> bool) -> io::Result<(Vec<Weight>, bool)> {
    let home = device(&std::fs::symlink_metadata(dir)?);
    let mut seen = 0u64;
    let mut out = Vec::new();
    let mut whole = true;
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let Ok(meta) = item.metadata() else { continue };
        let mut w = Weight {
            name: item.file_name().to_string_lossy().into_owned(),
            dir: meta.is_dir(),
            bytes: 0,
            files: 0,
        };
        if whole {
            whole = tally(&item.path(), &meta, home, &mut w, &mut seen, go_on);
        }
        out.push(w);
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    Ok((out, whole))
}

fn tally(
    path: &Path,
    meta: &std::fs::Metadata,
    home: u64,
    w: &mut Weight,
    seen: &mut u64,
    go_on: &mut dyn FnMut(u64) -> bool,
) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    if !meta.is_dir() {
        w.bytes += meta.len();
        w.files += 1;
        *seen += 1;
        return !seen.is_multiple_of(4096) || go_on(*seen);
    }
    if device(meta) != home {
        return true;
    }
    let Ok(items) = std::fs::read_dir(path) else {
        return true;
    };
    for item in items.flatten() {
        let Ok(meta) = item.metadata() else { continue };
        if !tally(&item.path(), &meta, home, w, seen, go_on) {
            return false;
        }
    }
    true
}

#[cfg(unix)]
fn device(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::dev(meta)
}

#[cfg(not(unix))]
fn device(_: &std::fs::Metadata) -> u64 {
    0
}
