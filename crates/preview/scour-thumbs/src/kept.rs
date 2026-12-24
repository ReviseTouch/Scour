//! Scour's own store of small pictures, for a system that keeps none to
//! share: Android's media pictures are the system's, and the rest were made
//! again at every start (7 December).
//!
//! A picture is kept under a name made of its file's path, size and change
//! time. A changed file is a new name, and its old picture is never asked
//! for again; the store goes past its size and the pictures read least
//! lately go first. A file nothing could picture is kept as an empty entry
//! and not tried again for [`FAILED_FOR`]. The bytes are the caller's —
//! any encoding — and nothing here decodes them.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How long a file that could not be pictured is not tried again.
pub const FAILED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// A picture read is marked as read when it was last marked longer ago:
/// a write per read would wear the flash for an order nobody needs finer.
const TOUCHED_WITHIN: Duration = Duration::from_secs(60 * 60);
/// What a trim leaves, of the cap: room for many pictures before the next.
const TRIM_TO: (u64, u64) = (3, 4);

/// What the store holds of a file as it is now.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// Its picture, as it was put.
    Picture(Vec<u8>),
    /// Nothing could picture it lately.
    Failed,
    /// Nothing kept: make it.
    Missing,
}

/// The store, in a directory of its own; every file in it is the store's.
#[derive(Debug)]
pub struct Kept {
    dir: PathBuf,
    cap: u64,
    /// The bytes held, counted at the first put; `None` until then.
    used: Mutex<Option<u64>>,
}

impl Kept {
    /// A store in `dir`, made when missing, holding at most about `cap`
    /// bytes.
    pub fn new(dir: PathBuf, cap: u64) -> Kept {
        let _ = std::fs::create_dir_all(&dir);
        Kept {
            dir,
            cap,
            used: Mutex::new(None),
        }
    }

    /// What is kept of `path` at this `size` and change time.
    pub fn get(&self, path: &Path, size: u64, modified: SystemTime) -> Found {
        let at = self.dir.join(name(path, size, modified));
        let Ok(mut file) = File::options().read(true).write(true).open(&at) else {
            return Found::Missing;
        };
        let Ok(meta) = file.metadata() else {
            return Found::Missing;
        };
        let age = meta
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .unwrap_or_default();
        if meta.len() == 0 {
            if age < FAILED_FOR {
                return Found::Failed;
            }
            drop(file);
            let _ = std::fs::remove_file(&at);
            return Found::Missing;
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        if file.read_to_end(&mut bytes).is_err() {
            return Found::Missing;
        }
        if age > TOUCHED_WITHIN {
            let _ = file.set_modified(SystemTime::now());
        }
        Found::Picture(bytes)
    }

    /// `bytes` kept as the picture of `path` at this `size` and change time.
    pub fn put(&self, path: &Path, size: u64, modified: SystemTime, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.write(&name(path, size, modified), bytes);
    }

    /// Nothing could picture `path` at this `size` and change time.
    pub fn failed(&self, path: &Path, size: u64, modified: SystemTime) {
        self.write(&name(path, size, modified), &[]);
    }

    /// The bytes the store holds now.
    pub fn used(&self) -> u64 {
        entries(&self.dir).iter().map(|e| e.2).sum()
    }

    /// Everything let go of.
    pub fn clear(&self) {
        for (path, _, _) in entries(&self.dir) {
            let _ = std::fs::remove_file(path);
        }
        if let Ok(mut used) = self.used.lock() {
            *used = Some(0);
        }
    }

    /// Written whole beside its name and then renamed over it, so a reader
    /// never sees half of it, nor does another process putting the same.
    fn write(&self, name: &str, bytes: &[u8]) {
        let at = self.dir.join(name);
        let part = self.dir.join(format!("{name}.{}", std::process::id()));
        let written = File::create(&part)
            .and_then(|mut f| f.write_all(bytes))
            .and_then(|()| std::fs::rename(&part, &at));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
            return;
        }
        let over = {
            let Ok(mut used) = self.used.lock() else {
                return;
            };
            // Counted once, this picture with the rest; then kept count of.
            let now = match *used {
                Some(n) => n + bytes.len() as u64,
                None => self.used(),
            };
            *used = Some(now);
            now > self.cap
        };
        if over {
            self.trim();
        }
    }

    /// The pictures read least lately let go of, down to a share of the cap.
    fn trim(&self) {
        let mut all = entries(&self.dir);
        all.sort_by_key(|e| e.1);
        let mut held: u64 = all.iter().map(|e| e.2).sum();
        let goal = self.cap / TRIM_TO.1 * TRIM_TO.0;
        for (path, _, len) in all {
            if held <= goal {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                held -= len;
            }
        }
        if let Ok(mut used) = self.used.lock() {
            *used = Some(held);
        }
    }
}

/// Every file of the store: where, when last read or written, how long.
fn entries(dir: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((e.path(), at, meta.len()))
        })
        .collect()
}

/// The name a file's picture is kept under: FNV-1a, 128 bits, of its path,
/// size and change time — wide enough that two files never meet.
fn name(path: &Path, size: u64, modified: SystemTime) -> String {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let since = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let mut h = OFFSET;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u128::from(*b);
            h = h.wrapping_mul(PRIME);
        }
    };
    feed(path.as_os_str().as_encoded_bytes());
    feed(&[0]);
    feed(&size.to_le_bytes());
    feed(&since.as_secs().to_le_bytes());
    feed(&since.subsec_nanos().to_le_bytes());
    format!("{h:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn a_picture_put_is_found_while_its_file_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::new(dir.path().join("t"), 1 << 20);
        let file = Path::new("/storage/emulated/0/DCIM/a.jpg");
        assert_eq!(kept.get(file, 10, at(5)), Found::Missing);
        kept.put(file, 10, at(5), b"webp");
        assert_eq!(kept.get(file, 10, at(5)), Found::Picture(b"webp".to_vec()));
        // Written again, or grown: another file as far as the store knows.
        assert_eq!(kept.get(file, 10, at(6)), Found::Missing);
        assert_eq!(kept.get(file, 11, at(5)), Found::Missing);
        assert_eq!(
            kept.get(Path::new("/storage/emulated/0/DCIM/b.jpg"), 10, at(5)),
            Found::Missing
        );
    }

    #[test]
    fn a_file_nothing_could_picture_is_left_alone_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::new(dir.path().to_path_buf(), 1 << 20);
        let file = Path::new("/sdcard/broken.mp4");
        kept.failed(file, 3, at(1));
        assert_eq!(kept.get(file, 3, at(1)), Found::Failed);
        // A day on, it is tried again.
        let marker = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        File::options()
            .write(true)
            .open(marker.path())
            .unwrap()
            .set_modified(SystemTime::now() - FAILED_FOR - Duration::from_secs(1))
            .unwrap();
        assert_eq!(kept.get(file, 3, at(1)), Found::Missing);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn past_its_cap_the_store_lets_go_of_what_was_read_least_lately() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::new(dir.path().to_path_buf(), 1000);
        let file = |i: u64| PathBuf::from(format!("/p/{i}.jpg"));
        let age = |i: u64, hours: u64| {
            let p = dir.path().join(name(&file(i), 1, at(1)));
            File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(hours * 3600))
                .unwrap();
        };
        for i in 0..9 {
            kept.put(&file(i), 1, at(1), &[7; 100]);
            age(i, 100 - i);
        }
        // The oldest, read now: it is the newest.
        assert!(matches!(kept.get(&file(0), 1, at(1)), Found::Picture(_)));
        assert_eq!(kept.used(), 900);
        kept.put(&file(9), 1, at(1), &[7; 200]);
        assert!(kept.used() <= 750, "{}", kept.used());
        assert!(matches!(kept.get(&file(0), 1, at(1)), Found::Picture(_)));
        assert!(matches!(kept.get(&file(9), 1, at(1)), Found::Picture(_)));
        assert_eq!(kept.get(&file(1), 1, at(1)), Found::Missing);
        assert_eq!(kept.get(&file(2), 1, at(1)), Found::Missing);
    }

    #[test]
    fn cleared_the_store_holds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::new(dir.path().to_path_buf(), 1 << 20);
        kept.put(Path::new("/a"), 1, at(1), b"x");
        kept.failed(Path::new("/b"), 1, at(1));
        kept.clear();
        assert_eq!(kept.used(), 0);
        assert_eq!(kept.get(Path::new("/a"), 1, at(1)), Found::Missing);
    }
}
