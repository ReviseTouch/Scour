//! A film's subtitles read through its cues, cold and then warm:
//! `cargo run --release -p scour-tags --example subs_look -- FILE…`

use std::time::Instant;

/// The file's pages dropped from the cache, so the next read is the disk's.
fn cold(path: &str) {
    #[cfg(target_os = "linux")]
    if let Ok(f) = std::fs::File::open(path) {
        use std::os::fd::AsRawFd;
        // SAFETY: an open descriptor, the whole file, advice only.
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    // A Mac has no such advice: the second read is warm there too.
    #[cfg(not(target_os = "linux"))]
    let _ = path;
}

fn main() {
    for arg in std::env::args().skip(1) {
        let path = std::path::Path::new(&arg);
        cold(&arg);
        let start = Instant::now();
        let lines = scour_tags::subtitles(path).unwrap_or_default();
        let cold_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        let again = scour_tags::subtitles(path).unwrap_or_default().len();
        let warm_ms = start.elapsed().as_secs_f64() * 1000.0;
        let streams = lines
            .iter()
            .map(|l| l.stream)
            .collect::<std::collections::BTreeSet<_>>();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        println!(
            "{:30} {:6} lines in {:2} streams  cold {cold_ms:6.1} ms  warm {warm_ms:5.1} ms ({again})",
            name.chars().take(30).collect::<String>(),
            lines.len(),
            streams.len()
        );
        if let Some(l) = lines.iter().find(|l| l.at.as_secs() > 600) {
            println!("    {:?} at {:?}: {}", l.language, l.at, l.text);
        }
    }
}
