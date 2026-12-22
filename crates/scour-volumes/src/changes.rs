//! Waiting for a disk to come or go, without asking the whole machine again.

use std::time::Duration;

/// Something to wait on until the set of mounted volumes may have changed.
/// "May": an answer of yes is a reason to [`crate::look`] again, not a diff.
pub struct Changes {
    #[cfg(target_os = "linux")]
    table: Option<std::fs::File>,
    #[cfg(windows)]
    letters: u32,
    #[cfg(target_os = "macos")]
    queue: Option<std::os::fd::OwnedFd>,
}

impl std::fmt::Debug for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changes").finish_non_exhaustive()
    }
}

impl Default for Changes {
    fn default() -> Self {
        Self::new()
    }
}

impl Changes {
    /// From now on: what was mounted before this is not a change.
    pub fn new() -> Changes {
        Changes {
            // Held open: the kernel tells this open file about every mount
            // since the last poll of it, so nothing between two waits is lost.
            #[cfg(target_os = "linux")]
            table: std::fs::File::open("/proc/self/mountinfo").ok(),
            #[cfg(windows)]
            letters: crate::windows::letters(),
            #[cfg(target_os = "macos")]
            queue: mount_queue(),
        }
    }

    /// Block until something is mounted or unmounted, or `timeout` passes;
    /// true for the first.
    pub fn wait(&mut self, timeout: Duration) -> bool {
        #[cfg(target_os = "linux")]
        return self.wait_linux(timeout);
        #[cfg(windows)]
        return self.wait_windows(timeout);
        #[cfg(target_os = "macos")]
        return self.wait_mac(timeout);
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            std::thread::sleep(timeout);
            false
        }
    }

    #[cfg(target_os = "linux")]
    fn wait_linux(&mut self, timeout: Duration) -> bool {
        use std::os::fd::AsRawFd;
        let Some(table) = &self.table else {
            std::thread::sleep(timeout);
            return false;
        };
        let mut fd = libc::pollfd {
            fd: table.as_raw_fd(),
            events: libc::POLLPRI,
            revents: 0,
        };
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: one pollfd, as counted.
        let n = unsafe { libc::poll(&mut fd, 1, ms) };
        n > 0 && fd.revents & (libc::POLLPRI | libc::POLLERR) != 0
    }

    #[cfg(target_os = "macos")]
    fn wait_mac(&mut self, timeout: Duration) -> bool {
        use std::os::fd::AsRawFd;
        let Some(queue) = &self.queue else {
            std::thread::sleep(timeout);
            return false;
        };
        let most = libc::timespec {
            tv_sec: timeout.as_secs().try_into().unwrap_or(libc::time_t::MAX),
            tv_nsec: timeout.subsec_nanos().into(),
        };
        let mut heard = std::mem::MaybeUninit::<libc::kevent>::uninit();
        // SAFETY: nothing to change, and room for the one event asked for.
        let n = unsafe {
            libc::kevent(
                queue.as_raw_fd(),
                std::ptr::null(),
                0,
                heard.as_mut_ptr(),
                1,
                &most,
            )
        };
        n > 0
    }

    /// Windows says nothing when a letter appears, so the letters are compared
    /// every two seconds: one call, which touches no drive.
    #[cfg(windows)]
    fn wait_windows(&mut self, timeout: Duration) -> bool {
        let began = std::time::Instant::now();
        loop {
            let now = crate::windows::letters();
            if now != self.letters {
                self.letters = now;
                return true;
            }
            let left = timeout.saturating_sub(began.elapsed());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(left.min(Duration::from_secs(2)));
        }
    }
}

/// A queue the kernel puts every mount and unmount on, from now on: what
/// happens between two waits stays on it.
#[cfg(target_os = "macos")]
fn mount_queue() -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // `sys/mount.h`: a filesystem came, left, or was mounted another way.
    const CAME: u32 = 0x0008;
    const LEFT: u32 = 0x0010;
    const CHANGED: u32 = 0x0100;
    // SAFETY: a new descriptor, owned from here on; one change is read from
    // `ask`, and no event is asked for.
    unsafe {
        let fd = libc::kqueue();
        if fd < 0 {
            return None;
        }
        let queue = OwnedFd::from_raw_fd(fd);
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        let ask = libc::kevent {
            ident: 0,
            filter: libc::EVFILT_FS,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: CAME | LEFT | CHANGED,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let none = std::ptr::null_mut();
        (libc::kevent(queue.as_raw_fd(), &ask, 1, none, 0, std::ptr::null()) == 0).then_some(queue)
    }
}
