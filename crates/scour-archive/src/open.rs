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
        self.written = Some(write_file(content, self.to, member.modified)?);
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
        self.done.bytes += write_file(content, &free(&at), member.modified)?;
        self.done.files += 1;
        Ok(())
    }
}

fn write_file(content: &mut dyn Read, to: &Path, modified: Option<i64>) -> Result<u64, Error> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = (|| -> io::Result<u64> {
        let mut file = File::create(&part)?;
        let n = io::copy(content, &mut file)?;
        if let Some(secs) = modified.and_then(|s| u64::try_from(s).ok()) {
            file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))?;
        }
        Ok(n)
    })();
    match written.and_then(|n| std::fs::rename(&part, to).map(|()| n)) {
        Ok(n) => Ok(n),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e.into())
        }
    }
}
