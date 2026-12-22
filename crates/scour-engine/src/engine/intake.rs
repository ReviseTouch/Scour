//! Changes on their way in: a burst as one batch, and what arrives during a
//! walk taken in at once rather than after it.

use super::*;
use crossbeam_channel::Receiver;

/// The most changes kept for going through again after a walk. Past it they wait
/// in the channel, and a full channel slows the watcher.
const HELD_MOST: usize = 200_000;

/// One batch: a hundred changes cost barely more than one.
const TOGETHER: usize = 4_096;

/// The queue the watchers fill, and what a walk made of it.
pub(super) struct Intake {
    pub(super) changes: Receiver<Box<Change>>,
    /// Taken in during a walk, to go through once more after it: the walk may have
    /// read a folder before a file in it went, and put the row back.
    held: std::collections::VecDeque<Change>,
    /// When what a walk's changes brought is shown next, and the wait after that.
    show: Show,
    unseen: bool,
}

impl Intake {
    pub(super) fn new(changes: Receiver<Box<Change>>) -> Intake {
        Intake {
            changes,
            held: Default::default(),
            show: Show {
                at: Instant::now(),
                every: SHOW_FIRST,
            },
            unseen: false,
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.held.len() >= HELD_MOST
    }

    /// Nothing waits, neither held nor in the channel.
    pub(super) fn is_empty(&self) -> bool {
        self.held.is_empty() && self.changes.is_empty()
    }

    /// `first` and whatever is behind it, as one batch.
    pub(super) fn gather(&self, first: Change) -> Vec<Change> {
        let mut batch = vec![first];
        while batch.len() < TOGETHER
            && let Ok(more) = self.changes.try_recv()
        {
            batch.push(*more);
        }
        batch
    }

    /// The next of what was held during a walk, in the order it came.
    pub(super) fn again(&mut self) -> Vec<Change> {
        let n = self.held.len().min(TOGETHER);
        self.held.drain(..n).collect()
    }

    /// Something for the next turn, behind what is already held.
    pub(super) fn hold(&mut self, change: Change) {
        self.held.push_back(change);
    }

    /// Before a walk: its changes are shown a second in, then ever more seldom,
    /// since each showing is a segment.
    pub(super) fn walk_begins(&mut self) {
        self.show = Show {
            at: Instant::now() + SHOW_FIRST,
            every: SHOW_FIRST,
        };
        self.unseen = false;
    }

    /// Take a batch in while a walk goes on. A walk of a large disk is minutes,
    /// and a file made meanwhile was not to be found until it ended.
    pub(super) fn during_a_walk(&mut self, shared: &Shared, first: Change) {
        let batch = self.gather(first);
        // A lost subtree is walked after this walk, not inside it.
        let now: Vec<Change> = batch
            .iter()
            .filter(|c| !matches!(c, Change::Rescan { .. }))
            .cloned()
            .collect();
        self.held.extend(batch);
        if now.is_empty() {
            return;
        }
        let count = now.len() as u64;
        match shared.index.apply(&mut now.into_iter()) {
            Ok(r) => {
                self.unseen |= r.removed + r.subtrees_removed < count;
                if r.removed + r.subtrees_removed > 0 {
                    shared.touched();
                }
            }
            // Gone through again after the walk, where a failure is acted on.
            Err(_) => return,
        }
        let watched = shared.watchers.load(Ordering::Relaxed) > 0;
        if self.unseen && watched && Instant::now() >= self.show.at {
            if shared.index.publish().is_ok() {
                self.unseen = false;
                shared.touched();
            }
            self.show.later();
        }
    }
}
