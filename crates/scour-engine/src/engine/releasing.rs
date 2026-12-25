//! Giving back what the queries brought into memory.

use super::*;

/// The least a followed index keeps its tables for: a release a few seconds
/// after the last question would drop them between a face's two pages.
const FOLLOWED: Duration = Duration::from_secs(30);

impl Shared {
    /// Whether a face is reading its page again as the index moves: a waiting
    /// one was told so no longer ago than anything read is held for.
    fn followed(&self, now: Instant) -> bool {
        let held = release_after().max(FOLLOWED);
        let told = *self.told.lock();
        told.is_some_and(|at| now.saturating_duration_since(at) < held)
    }

    /// Whether it is time: for the pages of the last heavy query, or for the
    /// tables kept for a face that has gone or has had nothing new to read.
    pub(super) fn release_due(&self, now: Instant) -> bool {
        now.saturating_duration_since(*self.last_read.lock()) >= release_after()
            && (self.read_since_release.load(Ordering::Relaxed)
                || self.kept.load(Ordering::Relaxed) && !self.followed(now))
    }

    /// Give back the index's pages and what was made of them, all but the
    /// tables a face following the index asks for with every page.
    pub(super) fn release(&self, now: Instant) {
        self.read_since_release.store(false, Ordering::Relaxed);
        *self.prepared.write() = None;
        *self.similar.lock() = None;
        self.zips.release_memory();
        if !self.release_index(now) {
            self.twins.lock().release_memory();
            self.kept.store(false, Ordering::Relaxed);
        }
    }

    /// The index's part of it. Says whether its tables were kept.
    pub(super) fn release_index(&self, now: Instant) -> bool {
        let followed = self.followed(now);
        self.index.release_memory(followed);
        self.kept.fetch_or(followed, Ordering::Relaxed);
        followed
    }
}
