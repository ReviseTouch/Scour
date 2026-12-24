//! A reading thread that gives way: to whoever is at the desk for the CPU,
//! and to every other reader for the disk. For the thread that calls it only,
//! so it ends with the reading.

/// Lower this thread's disk and CPU priority as far as the system allows.
pub fn give_way() {
    sys::give_way();
}

#[cfg(target_os = "linux")]
mod sys {
    /// `IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT`; who 0 is this thread.
    const IDLE: libc::c_long = 3 << 13;
    const WHO_PROCESS: libc::c_long = 1;

    pub(super) fn give_way() {
        // SAFETY: plain system calls on this thread; failure leaves it as it was.
        unsafe {
            libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0 as libc::c_long, IDLE);
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    /// Its class of work, which the system weighs for the CPU and the disk
    /// both. Not `setpriority`, whose `PRIO_PROCESS` is one thread on Linux
    /// and the whole process here, and which nobody but root can take back:
    /// one long search left the service at nice 10 for as long as it ran
    /// (`docs/MEASUREMENTS.md`, 2026-12-24).
    pub(super) fn give_way() {
        // SAFETY: as above.
        unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0) };
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };

    /// Background mode lowers the thread's I/O and memory priority as well.
    pub(super) fn give_way() {
        // SAFETY: the pseudo-handle of this thread.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod sys {
    pub(super) fn give_way() {}
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn a_thread_that_gives_way_is_idle_and_the_next_is_not() {
        let class = || unsafe { libc::syscall(libc::SYS_ioprio_get, 1 as libc::c_long, 0 as libc::c_long) } >> 13;
        std::thread::spawn(move || {
            super::give_way();
            assert_eq!(class(), 3);
        })
        .join()
        .unwrap();
        std::thread::spawn(move || assert_ne!(class(), 3))
            .join()
            .unwrap();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn a_thread_that_gives_way_takes_nobody_with_it() {
        // SAFETY: both ask about the caller alone, one writing what it is given.
        let nice = || unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        let class = || unsafe {
            let (mut class, mut priority) = (libc::qos_class_t::QOS_CLASS_UNSPECIFIED, 0);
            libc::pthread_get_qos_class_np(libc::pthread_self(), &mut class, &mut priority);
            class as u32
        };
        let before = (nice(), class());
        std::thread::spawn(move || {
            super::give_way();
            assert_eq!(class(), libc::qos_class_t::QOS_CLASS_UTILITY as u32);
        })
        .join()
        .unwrap();
        assert_eq!((nice(), class()), before);
    }
}
