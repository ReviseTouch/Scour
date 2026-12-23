//! Looking again at what stopped announcing itself.
//!
//! **A write through a shared mapping produces no event**: it is a page fault, not
//! a syscall, so nothing reaches `fsnotify`. Paths an event arrived for are re-read
//! on a widening clock — 0.55 µs a `statx`, against 1.3 s a pass over `/proc/*/maps`.

mod list;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use scour_core::{ChangeSink, SourceId};

use list::{List, Seen};

/// Looks due this close to each other are made together, or thousands of paths
/// a while old are as many wakings.
const TOGETHER: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Shared {
    list: Mutex<List>,
    wake: Condvar,
    stop: AtomicBool,
}

/// What this module compares a file against: its length and when it changed.
/// One reader, because the cheap way to read those two is not portable.
fn shape(md: &std::fs::Metadata) -> (u64, i64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (md.size(), md.mtime())
    }
    #[cfg(not(unix))]
    {
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (md.len(), mtime)
    }
}

fn shared() -> &'static Arc<Shared> {
    static IT: OnceLock<Arc<Shared>> = OnceLock::new();
    IT.get_or_init(|| {
        let it: Arc<Shared> = Arc::default();
        let theirs = Arc::clone(&it);
        // One thread, whatever the watcher is and however many sources there are.
        // It sleeps on a condition variable, so an idle list costs no wake-ups.
        let _ = std::thread::Builder::new()
            .name("scour-revisit".into())
            .spawn(move || run(&theirs));
        it
    })
}

/// Remember a path, or move one already remembered back to the first tier.
/// Takes the metadata the look already read: no syscall.
pub(crate) fn note(
    path: &str,
    id: SourceId,
    real_modes: bool,
    sink: &Arc<dyn ChangeSink>,
    md: Option<&std::fs::Metadata>,
) {
    // A directory has no content to be written behind our back.
    let Some(md) = md.filter(|md| !md.is_dir()) else {
        return;
    };
    let (size, mtime) = shape(md);
    let seen = Seen {
        id,
        real_modes,
        sink: Arc::clone(sink),
        size,
        mtime,
    };
    shared().note(path, seen);
}

impl Shared {
    fn note(&self, path: &str, seen: Seen) {
        let Ok(mut list) = self.list.lock() else {
            return;
        };
        let sooner = list.note(path, seen, Instant::now());
        drop(list);
        if sooner {
            self.wake.notify_one();
        }
    }
}

// Only the fanotify reader calls this, and that is Linux.
#[cfg(target_os = "linux")]
/// Stop looking at a path: the kernel has said its content is final.
/// `FAN_CLOSE_WRITE` arrives at `munmap` for a mapping, because `MAP_SHARED` holds
/// a reference to the open file and `__fput` runs when the last one goes.
pub(crate) fn forget(path: &str) {
    // Nothing has ever been noted: do not start the thread to say so.
    let Some(it) = started() else { return };
    if let Ok(mut list) = it.list.lock() {
        list.forget(path);
    }
}

// Only the fanotify reader calls this, and that is Linux.
#[cfg(target_os = "linux")]
fn started() -> Option<&'static Arc<Shared>> {
    // `shared()` starts the thread, so only touch it once something is on the list.
    if LIVE.load(Ordering::Relaxed) {
        Some(shared())
    } else {
        None
    }
}

static LIVE: AtomicBool = AtomicBool::new(false);

fn run(it: &Arc<Shared>) {
    LIVE.store(true, Ordering::Relaxed);
    let mut due: Vec<Arc<str>> = Vec::new();
    while !it.stop.load(Ordering::Relaxed) {
        {
            let Ok(mut list) = it.list.lock() else {
                return;
            };
            let now = Instant::now();
            due.clear();
            list.take_due(now, &mut due);
            if due.is_empty() {
                // Sleep until the earliest deadline. An empty list waits for ever.
                let wait = list.next().map_or(Duration::from_secs(3_600), |at| {
                    at.saturating_duration_since(now).max(TOGETHER)
                });
                list.asleep = list.next().map(|_| now + wait);
                let Ok(_woken) = it.wake.wait_timeout(list, wait) else {
                    return;
                };
                continue;
            }
        }

        for p in &due {
            // The lock is not held across the `stat` or the emit.
            let md = std::fs::symlink_metadata(crate::path::to_path(p));
            let Ok(mut list) = it.list.lock() else {
                return;
            };
            let Some(seen) = list.get_mut(p) else {
                continue;
            };
            match md {
                Ok(md) => {
                    let (size, mtime) = shape(&md);
                    if size == seen.size && mtime == seen.mtime {
                        continue;
                    }
                    seen.size = size;
                    seen.mtime = mtime;
                    let (id, real_modes, sink) = (seen.id, seen.real_modes, Arc::clone(&seen.sink));
                    drop(list);
                    crate::watch::look(id, real_modes, p, false, sink.as_ref());
                }
                // Gone. `look` turns that into a removal, as a watcher would.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let (id, real_modes, sink) = (seen.id, seen.real_modes, Arc::clone(&seen.sink));
                    list.forget(p);
                    drop(list);
                    crate::watch::look(id, real_modes, p, false, sink.as_ref());
                }
                Err(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::list::TIERS;
    use super::*;

    #[test]
    fn a_directory_is_never_remembered() {
        // A directory has no body a mapping could change behind a watcher's back.
        let dir = tempfile::tempdir().expect("tempdir");
        let md = std::fs::symlink_metadata(dir.path()).expect("stat");
        assert!(md.is_dir());
        let path = dir.path().to_string_lossy();
        let sink: Arc<dyn ChangeSink> = Arc::new(Discard);
        note(&path, SourceId(0), true, &sink, Some(&md));
        let mut list = shared().list.lock().expect("the list");
        assert!(list.get_mut(&path).is_none());
    }

    /// Heard of a file remembered as it is now, by a list and a thread of the
    /// test's own: a burst in another test would push it off the service's.
    fn remembered(file: &std::path::Path) -> Arc<Heard> {
        let it: Arc<Shared> = Arc::default();
        let theirs = Arc::clone(&it);
        std::thread::spawn(move || run(&theirs));
        let heard: Arc<Heard> = Arc::default();
        let (size, mtime) = shape(&std::fs::symlink_metadata(file).expect("stat"));
        let seen = Seen {
            id: SourceId(0),
            real_modes: true,
            sink: Arc::clone(&heard) as Arc<dyn ChangeSink>,
            size,
            mtime,
        };
        it.note(&file.to_string_lossy(), seen);
        heard
    }

    /// The whole point, end to end: a file changes with no event, and it is
    /// The mapped write is simulated: what matters is that content moved silently.
    #[test]
    fn a_change_nobody_announced_is_found_on_the_next_look() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("db.sqlite");
        std::fs::write(&file, b"one").expect("write");
        let heard = remembered(&file);

        // Changed behind the watcher's back, the way a mapped write would move it.
        std::fs::write(&file, b"one and then some more").expect("rewrite");

        let deadline = Instant::now() + TIERS[0] + Duration::from_secs(4);
        while Instant::now() < deadline && heard.count() == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            heard.count() > 0,
            "a file that changed without an event has to be found by looking again"
        );
    }

    /// And the other half: looking again must not *say* anything when nothing
    /// moved. A commit where there was none costs 87 ms on disk.
    #[test]
    fn a_look_that_finds_nothing_changed_says_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quiet.bin");
        std::fs::write(&file, b"unchanging").expect("write");
        let heard = remembered(&file);

        std::thread::sleep(TIERS[0] + Duration::from_secs(2));
        assert_eq!(
            heard.count(),
            0,
            "nothing moved, so nothing may be emitted — the list is not a clock that re-announces"
        );
    }

    #[derive(Debug, Default)]
    struct Heard(Mutex<usize>);
    impl Heard {
        fn count(&self) -> usize {
            *self.0.lock().expect("heard")
        }
    }
    impl ChangeSink for Heard {
        fn emit(&self, _: scour_core::Change) {
            *self.0.lock().expect("heard") += 1;
        }
    }

    #[derive(Debug)]
    struct Discard;
    impl ChangeSink for Discard {
        fn emit(&self, _: scour_core::Change) {}
    }
}
