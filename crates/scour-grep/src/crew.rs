//! How many read one disk, found out while they read: a few to begin with,
//! and one more whenever one of them has waited on the disk rather than
//! worked. Whether a file is cached is not known until it is read, and a Mac
//! that is short of memory keeps little of what a search read a minute ago.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Files between two looks at the clock.
const STRETCH: usize = 32;

/// The readers of one lane.
pub(crate) struct Crew {
    reading: AtomicUsize,
    most: usize,
}

impl Crew {
    pub(crate) fn new(reading: usize, most: usize) -> Crew {
        Crew {
            reading: AtomicUsize::new(reading),
            most,
        }
    }

    /// Room for one more, taken if there is.
    fn join(&self) -> bool {
        let room = self.reading.fetch_add(1, Ordering::Relaxed) < self.most;
        if !room {
            self.reading.fetch_sub(1, Ordering::Relaxed);
        }
        room
    }

    fn full(&self) -> bool {
        self.reading.load(Ordering::Relaxed) >= self.most
    }
}

/// One reader's look at its own clock, a stretch of files at a time.
pub(crate) struct Watch {
    files: usize,
    since: Option<(Instant, Duration)>,
}

impl Watch {
    pub(crate) fn new() -> Watch {
        Watch {
            files: 0,
            since: None,
        }
    }

    /// `files` more are read. Whether another reader should join: this one
    /// was off the CPU for over half of its stretch, and there is room.
    pub(crate) fn asks_for_one(&mut self, files: usize, crew: &Crew) -> bool {
        if crew.full() {
            return false;
        }
        self.files += files;
        let Some((began, cpu)) = self.since else {
            self.since = busy().map(|cpu| (Instant::now(), cpu));
            self.files = 0;
            return false;
        };
        if self.files < STRETCH {
            return false;
        }
        let (took, worked) = (began.elapsed(), busy().map(|now| now.saturating_sub(cpu)));
        (self.files, self.since) = (0, None);
        worked.is_some_and(|worked| worked * 2 < took) && crew.join()
    }
}

/// The CPU time this thread has had.
#[cfg(unix)]
fn busy() -> Option<Duration> {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writes one `timespec`.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) } == 0;
    ok.then(|| Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
}

#[cfg(not(unix))]
fn busy() -> Option<Duration> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Whether a reader that spends its stretch so asks for another.
    fn asks(crew: &Crew, each: impl Fn()) -> bool {
        let mut watch = Watch::new();
        (0..=STRETCH).any(|_| {
            each();
            watch.asks_for_one(1, crew)
        })
    }

    #[test]
    fn one_more_joins_a_reader_that_waits_and_none_one_that_works() {
        let crew = Crew::new(2, 3);
        let work = || {
            let began = busy().unwrap();
            while busy().unwrap() - began < Duration::from_micros(200) {}
        };
        assert!(!asks(&crew, work));
        let wait = || std::thread::sleep(Duration::from_millis(1));
        assert!(asks(&crew, wait));
        assert!(!asks(&crew, wait), "the crew is full");
    }
}
