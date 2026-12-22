//! A segment being built by the caller itself, with the lock let go.
//!
//! Its rows are in no segment and in no buffer until it lands, so whatever is
//! removed or replaced meanwhile has to be remembered for it: two threads writing
//! one file's row at once otherwise left the file with two.

use super::flush::Flight;
use super::*;
use scour_core::{Entry, PrefixSet, SourceId};

/// What was removed from a segment while it was in the air: single rows, in
/// `kill_paths` order once sorted, and whole folders.
type Late = (Vec<(u32, SourceId, String)>, PrefixSet);

/// A build under way. Dropped without landing — a failure, a panic — it leaves
/// nothing behind that somebody would wait for.
pub(super) struct Airborne<'a> {
    index: &'a NativeIndex,
    number: u64,
}

impl Drop for Airborne<'_> {
    fn drop(&mut self) {
        self.late();
    }
}

impl Airborne<'_> {
    fn late(&self) -> Late {
        let mut held = self.index.building.0.lock();
        let at = held.flights.iter().position(|f| f.number == self.number);
        let late = at.map(|i| held.flights.swap_remove(i));
        self.index.building.1.notify_all();
        late.map(|f| (f.doomed, f.gone)).unwrap_or_default()
    }

    /// Make the removals that waited. The caller holds the write lock and lists the
    /// segment in the same breath. Says whether there were any.
    pub(super) fn land(self, live: &mut Live) -> Result<bool> {
        let (doomed, gone) = self.late();
        let mut wanted: Vec<(u32, SourceId, &str)> = doomed
            .iter()
            .map(|(key, source, path)| (*key, *source, path.as_str()))
            .collect();
        wanted.sort_unstable_by_key(|(key, _, _)| *key);
        let mut any = !wanted.is_empty() && live.kill_paths(&wanted)? > 0;
        if !gone.is_empty() {
            any |= NativeIndex::kill_under(live, &gone)? > 0;
        }
        Ok(any)
    }

    /// The build failed: its rows, less the ones that were removed meanwhile.
    pub(super) fn turn_back(self, mut staged: Vec<Entry>) -> Vec<Entry> {
        let (doomed, gone) = self.late();
        let dead: std::collections::HashSet<u64> = doomed
            .iter()
            .map(|(_, source, path)| digest(*source, path))
            .collect();
        staged.retain(|e| !dead.contains(&digest(e.id.source, &e.path)) && !gone.covers(&e.path));
        staged
    }
}

impl NativeIndex {
    /// Say that these rows are being built. With the write lock held, before
    /// anybody can look for them.
    pub(super) fn depart(&self, number: u64, staged: &[Entry]) -> Airborne<'_> {
        self.building.0.lock().flights.push(Flight {
            number,
            paths: staged
                .iter()
                .map(|e| digest(e.id.source, &e.path))
                .collect(),
            ..Flight::default()
        });
        Airborne {
            index: self,
            number,
        }
    }
}
