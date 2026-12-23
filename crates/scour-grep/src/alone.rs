//! A reading thread that leaves files as they were: not dated by being read,
//! and not fetched when their data is in the cloud. A Mac takes both as the
//! word of a thread; elsewhere each file is opened so (`read::open_quietly`).

/// Leave the files this thread reads alone, until it ends. Whether the system
/// has given its word that none will be fetched: without it every file is
/// looked at before it is opened.
#[cfg(target_os = "macos")]
pub(crate) fn leave_files_alone() -> bool {
    // `sys/resource.h`; not in `libc`.
    const ATIME_UPDATES: libc::c_int = 2;
    const MATERIALIZE_DATALESS_FILES: libc::c_int = 3;
    const THIS_THREAD: libc::c_int = 1;
    const OFF: libc::c_int = 1;

    unsafe extern "C" {
        fn setiopolicy_np(
            kind: libc::c_int,
            scope: libc::c_int,
            policy: libc::c_int,
        ) -> libc::c_int;
    }

    // SAFETY: plain system calls on this thread; failure leaves it as it was.
    unsafe {
        setiopolicy_np(ATIME_UPDATES, THIS_THREAD, OFF);
        setiopolicy_np(MATERIALIZE_DATALESS_FILES, THIS_THREAD, OFF) == 0
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn leave_files_alone() -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::io::Read as _;
    use std::os::macos::fs::MetadataExt as _;
    use std::time::{Duration, SystemTime};

    /// Read once with a read time older than the last write, which is when a
    /// Mac writes one down.
    fn dated_by_reading(alone: bool) -> bool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "a needle").unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(86_400);
        let times = std::fs::FileTimes::new().set_accessed(long_ago);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_times(times).unwrap();
        drop(file);
        let at = || std::fs::metadata(&path).unwrap().st_atime();
        let before = at();
        std::thread::scope(|s| {
            s.spawn(|| {
                assert!(!alone || super::leave_files_alone());
                let mut text = String::new();
                let mut file = std::fs::File::open(&path).unwrap();
                file.read_to_string(&mut text).unwrap();
            });
        });
        at() != before
    }

    #[test]
    fn a_file_read_by_a_thread_that_leaves_it_alone_keeps_its_read_time() {
        assert!(dated_by_reading(false), "this disk writes no read times");
        assert!(!dated_by_reading(true));
    }
}
