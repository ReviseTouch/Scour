//! Asking the machine it runs on.

use crate::volume::Volume;

/// Every volume mounted now, in the system's own order; none when the machine
/// could not be asked. See [`try_look`].
pub fn look() -> Vec<Volume> {
    try_look().unwrap_or_default()
}

/// [`look`], with a machine that could not be asked kept apart from one that has
/// no volumes: `None` says nothing about what is mounted.
pub fn try_look() -> Option<Vec<Volume>> {
    #[cfg(target_os = "linux")]
    return crate::linux::look();
    #[cfg(windows)]
    return Some(crate::windows::look());
    #[cfg(target_os = "macos")]
    return crate::macos::look();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    return Some(Vec::new());
}

/// What may still be written at `at` right now, in bytes; zero where it cannot
/// be asked. A [`Volume::free`] is as old as its look, and a disk fills.
pub fn free(at: &str) -> u64 {
    #[cfg(target_os = "linux")]
    return crate::linux::space(at).1;
    #[cfg(windows)]
    return crate::windows::free(at);
    #[cfg(target_os = "macos")]
    return crate::macos::free(at);
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = at;
        0
    }
}
