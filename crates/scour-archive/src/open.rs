//! The three things done with an archive, whatever its format: list it, read
//! one member out, unpack it all.

use crate::format::{format_of, unpacked};
use crate::safe::{free, landing};
use crate::{Error, Format, Member, sevenzip, tarball, zipfile};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// What a reader hands its members to.
pub(crate) trait Visit {
    /// Read this member (`true`), pass it (`false`), or stop (`None`).
    fn wants(&mut self, member: &Member) -> Option<bool>;
    fn read(&mut self, member: &Member, content: &mut dyn Read) -> Result<(), Error>;
}

/// Every member, in the order the archive keeps them.
pub fn list(archive: &Path) -> Result<Vec<Member>, Error> {
    match format_of(archive)?.ok_or(Error::NotAnArchive)? {
        Format::Zip => zipfile::list(archive),
        Format::Tar(packing) => tarball::list(archive, packing),
        Format::SevenZip => sevenzip::list(archive),
        Format::Single(_) => Ok(vec![single(archive)?]),
        #[cfg(feature = "rar")]
        Format::Rar => crate::rarfile::list(archive),
        #[cfg(not(feature = "rar"))]
        Format::Rar => Err(Error::Unsupported("rar")),
    }
}

fn visit(archive: &Path, visitor: &mut dyn Visit) -> Result<(), Error> {
    match format_of(archive)?.ok_or(Error::NotAnArchive)? {
        Format::Zip => zipfile::visit(archive, visitor),
        Format::Tar(packing) => tarball::visit(archive, packing, visitor),
        Format::SevenZip => sevenzip::visit(archive, visitor),
        Format::Single(packing) => {
            let member = single(archive)?;
            if visitor.wants(&member) == Some(true) {
                visitor.read(&member, &mut unpacked(File::open(archive)?, packing)?)?;
            }
            Ok(())
        }
        #[cfg(feature = "rar")]
        Format::Rar => crate::rarfile::visit(archive, visitor),
        #[cfg(not(feature = "rar"))]
        Format::Rar => Err(Error::Unsupported("rar")),
    }
}

/// A file packed alone holds one member: its own name without the packing's.
fn single(archive: &Path) -> Result<Member, Error> {
    let meta = archive.metadata()?;
    let name = archive
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Member {
        path: name,
        dir: false,
        size: 0,
        packed: Some(meta.len()),
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64),
        encrypted: false,
    })
}

/// One member's bytes written to `to`, a file; the bytes written. Written
/// beside it first and moved into place, so a failure leaves nothing.
pub fn extract_one(archive: &Path, member: &str, to: &Path) -> Result<u64, Error> {
    let mut one = One {
        want: crate::member::tidy(member),
        to,
        written: None,
    };
    visit(archive, &mut one)?;
    one.written.ok_or_else(|| Error::Missing(member.to_owned()))
}

struct One<'a> {
    want: String,
    to: &'a Path,
    written: Option<u64>,
}

impl Visit for One<'_> {
    fn wants(&mut self, member: &Member) -> Option<bool> {
        if self.written.is_some() {
            return None;
        }
        Some(!member.dir && member.path == self.want)
    }

    fn read(&mut self, member: &Member, content: &mut dyn Read) -> Result<(), Error> {
        self.written = Some(write_file(content, self.to, member.modified, &mut || true)?);
        Ok(())
    }
}

/// What [`extract_all`] made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unpacked {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
}

/// Every member unpacked under `into`, folders made as needed. A file
/// already there is kept and the member takes the next free name,
/// `name (2).ext`. `go_on` sees each member first; a no stops the work with
/// [`Error::Stopped`], what was unpacked staying.
pub fn extract_all(
    archive: &Path,
    into: &Path,
    go_on: &mut dyn FnMut(&Member) -> bool,
) -> Result<Unpacked, Error> {
    std::fs::create_dir_all(into)?;
    let mut all = All {
        into: into.to_path_buf(),
        go_on,
        done: Unpacked::default(),
        stopped: false,
    };
    visit(archive, &mut all)?;
    if all.stopped {
        Err(Error::Stopped)
    } else {
        Ok(all.done)
    }
}

struct All<'a> {
    into: PathBuf,
    go_on: &'a mut dyn FnMut(&Member) -> bool,
    done: Unpacked,
    stopped: bool,
}

impl Visit for All<'_> {
    fn wants(&mut self, member: &Member) -> Option<bool> {
        if (self.go_on)(member) {
            Some(true)
        } else {
            self.stopped = true;
            None
        }
    }

    fn read(&mut self, member: &Member, content: &mut dyn Read) -> Result<(), Error> {
        let at = landing(&self.into, &member.path)?;
        if member.dir {
            std::fs::create_dir_all(&at)?;
            self.done.dirs += 1;
            return Ok(());
        }
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        self.done.bytes += write_file(content, &free(&at), member.modified, &mut || true)?;
        self.done.files += 1;
        Ok(())
    }
}

/// Live extraction progress handed to [`extract_selected`].
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    pub done_files: u64,
    pub total_files: u64,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current: &'a str,
}

/// Extract either all entries (`selected` empty) or the files/subtrees named in
/// `selected` into `into`, stripping each selected item's parent folder prefix
/// so a chosen file or folder lands directly under `into`. Returning `false`
/// from `progress` aborts with [`Error::Stopped`].
pub fn extract_selected(
    archive: &Path,
    into: &Path,
    selected: &[String],
    progress: &mut dyn FnMut(Progress<'_>) -> bool,
) -> Result<Unpacked, Error> {
    let targets: Vec<Target> = selected
        .iter()
        .map(|s| crate::member::tidy(s))
        .filter(|s| !s.is_empty())
        .map(|path| {
            let strip = match path.rsplit_once('/') {
                Some((parent, _)) if !parent.is_empty() => format!("{parent}/"),
                _ => String::new(),
            };
            Target {
                dir_prefix: format!("{path}/"),
                exact: path,
                strip,
            }
        })
        .collect();

    let all_members = list(archive)?;
    let (mut total_files, mut total_bytes) = (0u64, 0u64);
    for m in &all_members {
        if !m.dir && matches_targets(&m.path, &targets).is_some() {
            total_files += 1;
            total_bytes = total_bytes.saturating_add(m.size);
        }
    }

    std::fs::create_dir_all(into)?;
    let mut sel = Selected {
        into: into.to_path_buf(),
        targets,
        progress,
        total_files,
        total_bytes,
        done: Unpacked::default(),
        stopped: false,
    };
    visit(archive, &mut sel)?;
    if sel.stopped {
        Err(Error::Stopped)
    } else {
        Ok(sel.done)
    }
}

struct Target {
    exact: String,
    dir_prefix: String,
    strip: String,
}

fn matches_targets<'a>(member_path: &'a str, targets: &[Target]) -> Option<&'a str> {
    if targets.is_empty() {
        return Some(member_path);
    }
    for t in targets {
        if member_path == t.exact || member_path.starts_with(&t.dir_prefix) {
            return Some(member_path.strip_prefix(&t.strip).unwrap_or(member_path));
        }
    }
    None
}

struct Selected<'a> {
    into: PathBuf,
    targets: Vec<Target>,
    progress: &'a mut dyn FnMut(Progress<'_>) -> bool,
    total_files: u64,
    total_bytes: u64,
    done: Unpacked,
    stopped: bool,
}

impl Visit for Selected<'_> {
    fn wants(&mut self, member: &Member) -> Option<bool> {
        let Some(_) = matches_targets(&member.path, &self.targets) else {
            return Some(false);
        };
        if !(self.progress)(Progress {
            done_files: self.done.files,
            total_files: self.total_files,
            done_bytes: self.done.bytes,
            total_bytes: self.total_bytes,
            current: &member.path,
        }) {
            self.stopped = true;
            return None;
        }
        Some(true)
    }

    fn read(&mut self, member: &Member, content: &mut dyn Read) -> Result<(), Error> {
        let Some(rel) = matches_targets(&member.path, &self.targets) else {
            return Ok(());
        };
        let at = landing(&self.into, rel)?;
        if member.dir {
            std::fs::create_dir_all(&at)?;
            self.done.dirs += 1;
            return Ok(());
        }
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let target = free(&at);
        let done_files = self.done.files;
        let total_files = self.total_files;
        let base_bytes = self.done.bytes;
        let total_bytes = self.total_bytes;
        let current = member.path.as_str();
        let progress = &mut *self.progress;
        let written = write_file(content, &target, member.modified, &mut || {
            progress(Progress {
                done_files,
                total_files,
                done_bytes: base_bytes,
                total_bytes,
                current,
            })
        });
        match written {
            Ok(n) => {
                self.done.bytes += n;
                self.done.files += 1;
                let _ = (self.progress)(Progress {
                    done_files: self.done.files,
                    total_files: self.total_files,
                    done_bytes: self.done.bytes,
                    total_bytes: self.total_bytes,
                    current: &member.path,
                });
                Ok(())
            }
            Err(Error::Stopped) => {
                self.stopped = true;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

fn write_file(
    content: &mut dyn Read,
    to: &Path,
    modified: Option<i64>,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<u64, Error> {
    use std::io::Write as _;
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut aborted = false;
    let written = (|| -> io::Result<u64> {
        let mut file = File::create(&part)?;
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        let mut chunks = 0u32;
        loop {
            let n = content.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            total += n as u64;
            chunks += 1;
            if chunks & 15 == 0 && !go_on() {
                aborted = true;
                return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
            }
        }
        if let Some(secs) = modified.and_then(|s| u64::try_from(s).ok()) {
            file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))?;
        }
        Ok(total)
    })();
    if aborted {
        let _ = std::fs::remove_file(&part);
        return Err(Error::Stopped);
    }
    match written.and_then(|n| std::fs::rename(&part, to).map(|()| n)) {
        Ok(n) => Ok(n),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e.into())
        }
    }
}
