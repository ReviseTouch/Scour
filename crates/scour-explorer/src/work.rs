//! The work done on files: copied, moved, renamed, deleted, a folder made.
//! Every file is written beside its place and renamed into it, so a copy cut
//! short leaves no half file; nothing in the way is overwritten unless asked,
//! and a folder is never deleted to make room for a file.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// What to do when the name is taken where a thing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Conflict {
    /// Leave both where they are; the one in the way wins.
    Skip,
    /// A file over a file; a folder into a folder, its files over theirs.
    Replace,
    /// The newcomer takes `name (2)`.
    #[default]
    KeepBoth,
}

/// How far the work is; `go_on` hears it after every file and every MiB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub files: u64,
    pub bytes: u64,
    pub total_files: u64,
    pub total_bytes: u64,
    pub current: PathBuf,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Left where they were because the name was taken.
    pub skipped: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    /// `go_on` said no; what was done stays done.
    pub stopped: bool,
}

/// Copies each of `sources` into the folder `into`.
pub fn copy(
    sources: &[PathBuf],
    into: &Path,
    conflict: Conflict,
    go_on: &mut dyn FnMut(&Progress) -> bool,
) -> io::Result<Report> {
    transfer(sources, into, conflict, false, go_on)
}

/// Moves each of `sources` into the folder `into`: renamed on one disk,
/// copied and then deleted across two.
pub fn move_to(
    sources: &[PathBuf],
    into: &Path,
    conflict: Conflict,
    go_on: &mut dyn FnMut(&Progress) -> bool,
) -> io::Result<Report> {
    transfer(sources, into, conflict, true, go_on)
}

/// Deletes for good; the bin is [`crate::Bin`].
pub fn delete(paths: &[PathBuf]) -> Report {
    let mut report = Report::default();
    for path in paths {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            report.failed.push((path.clone(), "not found".into()));
            continue;
        };
        let (files, bytes) = if meta.is_dir() {
            tally(path)
        } else {
            (1, meta.len())
        };
        let done = if meta.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        match done {
            Ok(()) => {
                report.files += files;
                report.bytes += bytes;
                report.dirs += u64::from(meta.is_dir());
            }
            Err(e) => report.failed.push((path.clone(), e.to_string())),
        }
    }
    report
}

/// Gives `path` the name `name` in the same folder; its new path.
pub fn rename(path: &Path, name: &str) -> io::Result<PathBuf> {
    valid(name)?;
    let to = path.with_file_name(name);
    let only_case = path
        .file_name()
        .is_some_and(|old| old.to_string_lossy().to_lowercase() == name.to_lowercase());
    if std::fs::symlink_metadata(&to).is_ok() && !only_case {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(path, &to)?;
    Ok(to)
}

/// Makes the folder `name` in `into`; its path.
pub fn new_folder(into: &Path, name: &str) -> io::Result<PathBuf> {
    valid(name)?;
    let path = into.join(name);
    std::fs::create_dir(&path)?;
    Ok(path)
}

fn valid(name: &str) -> io::Result<()> {
    let bad = name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']);
    if bad {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "not a name"))
    } else {
        Ok(())
    }
}

struct Run<'a> {
    conflict: Conflict,
    moving: bool,
    go_on: &'a mut dyn FnMut(&Progress) -> bool,
    progress: Progress,
    report: Report,
}

fn transfer(
    sources: &[PathBuf],
    into: &Path,
    conflict: Conflict,
    moving: bool,
    go_on: &mut dyn FnMut(&Progress) -> bool,
) -> io::Result<Report> {
    if !std::fs::metadata(into)?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
    }
    let (mut total_files, mut total_bytes) = (0, 0);
    for source in sources {
        let (files, bytes) = tally(source);
        total_files += files;
        total_bytes += bytes;
    }
    let mut run = Run {
        conflict,
        moving,
        go_on,
        progress: Progress {
            files: 0,
            bytes: 0,
            total_files,
            total_bytes,
            current: PathBuf::new(),
        },
        report: Report::default(),
    };
    let home = into.canonicalize().unwrap_or_else(|_| into.to_path_buf());
    for source in sources {
        if run.report.stopped {
            break;
        }
        let Some(name) = source.file_name() else {
            run.report
                .failed
                .push((source.clone(), "not a name".into()));
            continue;
        };
        let real = source.canonicalize().unwrap_or_else(|_| source.clone());
        if real.is_dir() && home.starts_with(&real) {
            run.report
                .failed
                .push((source.clone(), "a folder cannot go inside itself".into()));
            continue;
        }
        let to = into.join(name);
        if let Err(e) = put(&mut run, source, &to) {
            run.report.failed.push((source.clone(), e.to_string()));
        }
    }
    Ok(run.report)
}

/// One thing from `from` to `to`, its name taken or not.
fn put(run: &mut Run, from: &Path, to: &Path) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    let mut to = to.to_path_buf();
    if let Ok(there) = std::fs::symlink_metadata(&to) {
        let same = same_file(from, &to);
        match (run.conflict, meta.is_dir() && there.is_dir()) {
            _ if same && run.moving => return Ok(()),
            (Conflict::Skip, _) => {
                run.report.skipped.push(from.to_path_buf());
                return Ok(());
            }
            (Conflict::Replace, true) if !same => return merge(run, from, &to),
            (Conflict::Replace, false) if !same && !there.is_dir() && !meta.is_dir() => {}
            _ => to = free(&to),
        }
    }
    if run.moving {
        match std::fs::rename(from, &to) {
            Ok(()) => {
                let (files, bytes) = if meta.is_dir() {
                    tally(&to)
                } else {
                    (1, meta.len())
                };
                run.report.dirs += u64::from(meta.is_dir());
                return step(run, &to, files, bytes);
            }
            Err(e) if e.kind() != io::ErrorKind::CrossesDevices => return Err(e),
            Err(_) => {}
        }
    }
    if meta.is_dir() {
        std::fs::create_dir(&to)?;
        run.report.dirs += 1;
        return merge(run, from, &to);
    }
    if meta.file_type().is_symlink() {
        link(from, &to)?;
    } else {
        write_file(run, from, &to, &meta)?;
    }
    if run.moving && !run.report.stopped {
        std::fs::remove_file(from)?;
    }
    Ok(())
}

/// A folder's things into a folder that is there already.
fn merge(run: &mut Run, from: &Path, to: &Path) -> io::Result<()> {
    for item in std::fs::read_dir(from)? {
        if run.report.stopped {
            return Ok(());
        }
        let item = item?;
        let target = to.join(item.file_name());
        if let Err(e) = put(run, &item.path(), &target) {
            run.report.failed.push((item.path(), e.to_string()));
        }
    }
    if run.moving && !run.report.stopped {
        // Left in place when something in it was skipped or failed.
        let _ = std::fs::remove_dir(from);
    }
    Ok(())
}

fn write_file(run: &mut Run, from: &Path, to: &Path, meta: &std::fs::Metadata) -> io::Result<()> {
    let part = part_of(to);
    let result = (|| {
        let mut src = std::fs::File::open(from)?;
        let mut dst = std::fs::File::create(&part)?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            run.progress.bytes += n as u64;
            run.report.bytes += n as u64;
            run.progress.current = from.to_path_buf();
            if !(run.go_on)(&run.progress) {
                run.report.stopped = true;
                return Ok(false);
            }
        }
        if let Ok(when) = meta.modified() {
            let _ = dst.set_modified(when);
        }
        // Shared storage on Android takes no modes; the copy stands anyway.
        let _ = dst.set_permissions(meta.permissions());
        Ok(true)
    })();
    match result {
        Ok(true) => {
            std::fs::rename(&part, to)?;
            run.report.files += 1;
            run.progress.files += 1;
            if !(run.go_on)(&run.progress) {
                run.report.stopped = true;
            }
            Ok(())
        }
        Ok(false) => {
            let _ = std::fs::remove_file(&part);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn step(run: &mut Run, at: &Path, files: u64, bytes: u64) -> io::Result<()> {
    run.report.files += files;
    run.report.bytes += bytes;
    run.progress.files += files;
    run.progress.bytes += bytes;
    run.progress.current = at.to_path_buf();
    if !(run.go_on)(&run.progress) {
        run.report.stopped = true;
    }
    Ok(())
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Moves one thing to exactly `to`, across disks if it must; `to` must be free.
pub(crate) fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
        other => return other,
    }
    let mut go_on = |_: &Progress| true;
    let mut run = Run {
        conflict: Conflict::Skip,
        moving: true,
        go_on: &mut go_on,
        progress: Progress {
            files: 0,
            bytes: 0,
            total_files: 0,
            total_bytes: 0,
            current: PathBuf::new(),
        },
        report: Report::default(),
    };
    put(&mut run, from, to)?;
    match run.report.failed.first() {
        Some((path, why)) => Err(io::Error::other(format!("{}: {why}", path.display()))),
        None => Ok(()),
    }
}

/// Files and bytes under `path`, links not followed.
pub(crate) fn tally(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if !meta.is_dir() {
        return (1, meta.len());
    }
    let Ok(items) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    items
        .flatten()
        .map(|item| tally(&item.path()))
        .fold((0, 0), |(f, b), (g, c)| (f + g, b + c))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn part_of(to: &Path) -> PathBuf {
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    to.with_file_name(name)
}

/// The first of `name (2).ext`, `name (3).ext`, … that is not taken.
pub(crate) fn free(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| path.to_path_buf())
}
