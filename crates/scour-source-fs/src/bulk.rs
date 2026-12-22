//! The files of a whole folder described by one call on a Mac.
//!
//! `getattrlistbulk` answers for a folder what `lstat` answers a file at a time.
//! The walk stays surefoot's; what it asks about a file is looked up here. Only
//! files: a folder may be a mount point or a firmlink, whose own attributes the
//! listing does not give, and a link is rare. Those are asked the ordinary way,
//! as is anything this could not read.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use scour_core::Meta;

/// Files of a folder asked about one at a time before the whole of it is read:
/// opening it costs about what three files do.
const ALONE: u32 = 3;

/// Enough for some eight hundred files a call.
const BUFFER: usize = 128 * 1024;

const COMMON: u32 = libc::ATTR_CMN_RETURNED_ATTRS
    | libc::ATTR_CMN_NAME
    | libc::ATTR_CMN_OBJTYPE
    | libc::ATTR_CMN_CRTIME
    | libc::ATTR_CMN_MODTIME
    | libc::ATTR_CMN_CHGTIME
    | libc::ATTR_CMN_ACCTIME
    | libc::ATTR_CMN_OWNERID
    | libc::ATTR_CMN_GRPID
    | libc::ATTR_CMN_ACCESSMASK;
const FILE: u32 =
    libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE | libc::ATTR_FILE_DATALENGTH;
const REGULAR: u32 = 1;

#[derive(Default)]
struct Folder {
    at: PathBuf,
    asked: u32,
    files: HashMap<OsString, Meta>,
    buffer: Vec<u8>,
}

thread_local! {
    /// The folder this reading thread is in: a walk visits all of one before the next.
    static FOLDER: RefCell<Folder> = RefCell::default();
}

/// What `lstat` would say of this file, or `None` to go and ask it.
pub(crate) fn meta(path: &Path) -> Option<Meta> {
    let (at, name) = (path.parent()?, path.file_name()?);
    FOLDER.with_borrow_mut(|f| {
        if f.at != at {
            f.at = at.to_owned();
            f.asked = 0;
            f.files.clear();
        }
        f.asked += 1;
        if f.asked == ALONE + 1 {
            // What was read before a failure is good; the rest is asked for.
            let _ = f.read();
        }
        f.files.remove(name)
    })
}

impl Folder {
    fn read(&mut self) -> std::io::Result<()> {
        let dir = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&self.at)?;
        self.buffer.resize(BUFFER, 0);
        let mut want = libc::attrlist {
            bitmapcount: libc::ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: COMMON,
            volattr: 0,
            dirattr: 0,
            fileattr: FILE,
            forkattr: 0,
        };
        loop {
            // SAFETY: an open folder, a filled request, and a buffer of the length given.
            let n = unsafe {
                libc::getattrlistbulk(
                    dir.as_raw_fd(),
                    (&raw mut want).cast(),
                    self.buffer.as_mut_ptr().cast(),
                    self.buffer.len(),
                    0,
                )
            };
            if n < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if n == 0 {
                return Ok(());
            }
            let mut rest = &self.buffer[..];
            for _ in 0..n {
                let length = Reader(rest).u32().unwrap_or(0) as usize;
                let Some((one, after)) = rest.split_at_checked(length).filter(|_| length > 4)
                else {
                    return Ok(());
                };
                if let Some((name, meta)) = file(one) {
                    self.files.insert(name.to_owned(), meta);
                }
                rest = after;
            }
        }
    }
}

/// The attributes of one entry, in the order of their bits; every one of them
/// must be there, or the numbers after a missing one are another's.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (now, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*now)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_ne_bytes)
    }
    fn i64(&mut self) -> Option<i64> {
        self.take().map(i64::from_ne_bytes)
    }
    /// A `timespec`, to the second.
    fn seconds(&mut self) -> Option<i64> {
        let at = self.i64()?;
        self.i64()?;
        Some(at)
    }
}

/// A regular file's name and metadata out of one packed entry.
fn file(entry: &[u8]) -> Option<(&OsStr, Meta)> {
    let mut r = Reader(entry.get(4..)?);
    let (common, _, _, files, _) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    let all = COMMON & !libc::ATTR_CMN_RETURNED_ATTRS;
    if common & all != all || files & FILE != FILE {
        return None;
    }
    let from = entry.len() - r.0.len();
    let (offset, length) = (r.u32()? as i32, r.u32()? as usize);
    let start = from.checked_add_signed(offset as isize)?;
    // The length counts the nul at its end.
    let name = entry.get(start..start + length.checked_sub(1)?)?;
    if r.u32()? != REGULAR {
        return None;
    }
    let (born, mtime, changed, atime) = (r.seconds()?, r.seconds()?, r.seconds()?, r.seconds()?);
    let (uid, gid, mode) = (r.u32()?, r.u32()?, r.u32()?);
    let (links, disk, size) = (r.u32()?, r.i64()?, r.i64()?);
    let meta = Meta {
        size,
        mtime,
        // As [`Meta::from_std`] has it.
        ctime: if born >= 0 { born } else { changed },
        atime,
        mode: i64::from(mode & 0o7777) | 0o100000,
        uid: i64::from(uid),
        gid: i64::from(gid),
        disk,
        items: -1,
        links: i64::from(links.max(1)),
    };
    Some((OsStr::from_bytes(name), meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(path: &Path) -> Meta {
        let md = std::fs::symlink_metadata(path).expect("stat");
        Meta::from_std(&md, md.is_dir())
    }

    /// Every number is the one `lstat` gives, for files of every shape a Mac has.
    #[test]
    fn a_file_is_described_as_lstat_describes_it() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let at = |n: &str| tmp.path().join(n);
        std::fs::write(at("boş"), b"").expect("write");
        std::fs::write(at("küçük İ.txt"), b"abc").expect("write");
        std::fs::write(at("large"), vec![7u8; 300_000]).expect("write");
        std::fs::hard_link(at("large"), at("second name")).expect("link");
        let sparse = std::fs::File::create(at("sparse")).expect("create");
        sparse.set_len(50_000_000).expect("length");
        std::fs::write(at("old"), b"x").expect("write");
        let past = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        let old = std::fs::File::options()
            .write(true)
            .open(at("old"))
            .expect("open");
        old.set_modified(past).expect("time");
        use std::os::unix::fs::PermissionsExt;
        let runs = std::fs::Permissions::from_mode(0o4751);
        std::fs::set_permissions(at("large"), runs).expect("mode");
        std::fs::create_dir(at("folder")).expect("mkdir");
        std::os::unix::fs::symlink("large", at("link")).expect("link");
        for n in 0..2_000 {
            std::fs::write(at(&format!("many-{n:04}-{}", "x".repeat(180))), b"1").expect("write");
        }
        let (mut answered, mut files) = (0, 0);
        for entry in std::fs::read_dir(tmp.path()).expect("list").flatten() {
            let path = entry.path();
            files += u32::from(entry.file_type().expect("type").is_file());
            if let Some(got) = meta(&path) {
                answered += 1;
                assert_eq!(got, asked(&path), "{}", path.display());
                assert!(entry.file_type().expect("type").is_file());
            }
        }
        assert!(answered >= files - ALONE, "{answered} of {files}");
        assert_eq!(meta(&at("not there")), None);
    }

    /// A damaged entry is no answer and no panic.
    #[test]
    fn a_short_entry_is_refused() {
        for n in 0..120 {
            assert!(file(&vec![0xff; n]).is_none());
            assert!(file(&vec![0; n]).is_none());
        }
    }
}
