//! A long list worked through on several threads, a stretch at a time.
//!
//! Equal shares finish together only on equal cores. On a chip whose cores
//! differ threefold the quick ones waited for the slow; here each thread takes
//! the next stretch when it is done with its last.

use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most of a list taken at once: 512 blocks are 16,384 rows, some tens of
/// microseconds.
const STRETCH: usize = 512;

/// Threads one question may use. `SCOUR_SEARCH_THREADS` overrides, for
/// measuring; 1 keeps every walk whole.
pub(crate) fn search_threads() -> usize {
    static ENV: OnceLock<Option<usize>> = OnceLock::new();
    let env = *ENV.get_or_init(|| {
        std::env::var("SCOUR_SEARCH_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
    });
    let chosen = env.unwrap_or_else(|| match SEARCH_THREADS.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8),
        n => n,
    });
    chosen.max(1)
}

/// How many threads one large walk is split over, as the settings say; zero
/// is the measured default, the cores up to eight. `SCOUR_SEARCH_THREADS`
/// still wins, which is how the measurements pin it.
static SEARCH_THREADS: AtomicUsize = AtomicUsize::new(0);

/// Split large walks over this many threads from now on; zero for the default.
pub fn set_search_threads(n: usize) {
    SEARCH_THREADS.store(n, Ordering::Relaxed);
}

/// Whether a walk of this many blocks is worth more than one thread, starting
/// one costing some ten microseconds. `SCOUR_SPLIT_BLOCKS` overrides, which is
/// how the tests put every walk they make through parts.
pub(crate) fn worth_sharing(blocks: usize) -> bool {
    static LEAST: OnceLock<usize> = OnceLock::new();
    let least = *LEAST.get_or_init(|| {
        std::env::var("SCOUR_SPLIT_BLOCKS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4_096)
    });
    blocks >= least && search_threads() > 1
}

/// Places in a list handed out in stretches, in order from its start or its end.
pub(crate) struct Stretches {
    len: usize,
    size: usize,
    from_end: bool,
    taken: AtomicUsize,
}

impl Stretches {
    pub(crate) fn of(len: usize, from_end: bool) -> Stretches {
        Stretches {
            len,
            // A short list still gives every thread a few.
            size: (len / (search_threads() * 8)).clamp(1, STRETCH),
            from_end,
            taken: AtomicUsize::new(0),
        }
    }

    /// The next stretch nobody has taken.
    pub(crate) fn next(&self) -> Option<Range<usize>> {
        let all = self.len.div_ceil(self.size);
        let taken = self.taken.fetch_add(1, Ordering::Relaxed);
        if taken >= all {
            return None;
        }
        let at = if self.from_end {
            all - 1 - taken
        } else {
            taken
        } * self.size;
        Some(at..(at + self.size).min(self.len))
    }
}

/// Run `work` on this many threads, the caller's own among them.
pub(crate) fn on_threads<S: Send>(threads: usize, work: impl Fn() -> S + Sync) -> Vec<S> {
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(&work)).collect();
        let mut done = vec![work()];
        done.extend(others.into_iter().map(|other| match other.join() {
            Ok(part) => part,
            Err(panic) => std::panic::resume_unwind(panic),
        }));
        done
    })
}

/// Work through this many blocks, on several threads where that is worth it.
/// Each thread makes one `S` of all the stretches it took.
pub(crate) fn shared<S: Send>(blocks: usize, work: impl Fn(&Stretches) -> S + Sync) -> Vec<S> {
    let stretches = Stretches::of(blocks, false);
    let threads = if worth_sharing(blocks) {
        search_threads()
    } else {
        1
    };
    on_threads(threads, || work(&stretches))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_handed_out_once_from_either_end() {
        for n in [0usize, 1, 31, 4_000, 70_000] {
            for from_end in [false, true] {
                let stretches = Stretches::of(n, from_end);
                let parts = on_threads(4, || {
                    let mut took: Vec<usize> = Vec::new();
                    while let Some(stretch) = stretches.next() {
                        // One thread's stretches come in the list's direction.
                        let on = took.last().is_none_or(|&l| (l < stretch.start) != from_end);
                        assert!(on, "{n} items, from the end: {from_end}");
                        took.extend(stretch);
                    }
                    took
                });
                let mut all: Vec<usize> = parts.concat();
                all.sort_unstable();
                assert!(all.into_iter().eq(0..n), "{n}");
            }
        }
    }
}
