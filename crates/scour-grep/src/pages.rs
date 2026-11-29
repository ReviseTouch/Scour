//! What a search leaves in the system's page cache: nothing it brought
//! there. A file read once for a pattern is not read again soon, and its
//! pages would push out what the desktop is using. A file whose first page
//! was in the cache already is somebody's, and is left as it was.
//!
//! Linux only: Windows is told a file is read front to back
//! (`FILE_FLAG_SEQUENTIAL_SCAN`), and its cache manager lets such pages go.

use std::fs::File;

/// A file opened for one read; dropped, its pages are let go if it was cold.
pub(crate) struct Passing {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::RawFd,
    #[cfg(target_os = "linux")]
    cold: bool,
}

impl Passing {
    #[cfg(target_os = "linux")]
    pub(crate) fn new(file: &File) -> Passing {
        use std::os::fd::AsRawFd as _;
        let fd = file.as_raw_fd();
        Passing {
            fd,
            cold: !first_page_cached(fd),
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn new(_file: &File) -> Passing {
        Passing {}
    }
}

#[cfg(target_os = "linux")]
impl Drop for Passing {
    fn drop(&mut self) {
        if self.cold {
            // SAFETY: the descriptor is the file's, which outlives this guard.
            unsafe { libc::posix_fadvise(self.fd, 0, 0, libc::POSIX_FADV_DONTNEED) };
        }
    }
}

/// Whether the file's first page is in the cache, asked of a mapping of it
/// (`mincore`), which reads nothing. Unknown counts as cached: left alone.
#[cfg(target_os = "linux")]
fn first_page_cached(fd: std::os::fd::RawFd) -> bool {
    // SAFETY: a read-only shared mapping of one page, unmapped before return.
    unsafe {
        let page = libc::sysconf(libc::_SC_PAGESIZE).max(4096) as usize;
        let at = libc::mmap(
            std::ptr::null_mut(),
            page,
            libc::PROT_READ,
            libc::MAP_SHARED,
            fd,
            0,
        );
        if at == libc::MAP_FAILED {
            return true;
        }
        let mut seen = [0u8; 1];
        let asked = libc::mincore(at, page, seen.as_mut_ptr());
        libc::munmap(at, page);
        asked != 0 || seen[0] & 1 != 0
    }
}
