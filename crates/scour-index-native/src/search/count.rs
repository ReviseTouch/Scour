//! Blocks asked for their matches, and how many of those there are.

use super::*;
use crate::columns::BLOCK;
use crate::matched::without;
use crate::parts::shared;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Blocks asked for their matches one after another: how many there were, and
/// how many rows were looked at for them.
pub(super) struct Reading<'a, 'q> {
    pub(super) seg: Segment<'a>,
    pub(super) sieve: Sieve<'a, 'q>,
    pub(super) conceals: Option<&'q Veto<'q>>,
    pub(super) counted: usize,
    pub(super) visited: u64,
}

impl<'a, 'q> Reading<'a, 'q> {
    pub(super) fn new(
        seg: &Segment<'a>,
        plan: &'q Plan,
        conceals: Option<&'q Veto<'q>>,
    ) -> Reading<'a, 'q> {
        Reading {
            seg: *seg,
            sieve: Sieve::new(seg, plan),
            conceals,
            counted: 0,
            visited: 0,
        }
    }

    /// The block's rows that match and are to be shown.
    #[inline]
    pub(super) fn matching(&mut self, block: u32) -> u32 {
        let from = block as usize * BLOCK;
        self.visited += self.seg.rows().saturating_sub(from).min(BLOCK) as u64;
        let mut found = self.sieve.matching(block as usize);
        if let Some(hides) = self.conceals {
            found = without(found, |i| hides(&self.seg, from + i));
        }
        self.counted += found.count_ones() as usize;
        found
    }
}

/// How many rows of these blocks match, and how many were looked at: all of
/// them, or enough to say there are `cap`. Threads are started for what the
/// first `alone` blocks leave.
pub(super) fn count_in(
    seg: &Segment<'_>,
    plan: &Plan,
    conceals: Option<&Veto<'_>>,
    blocks: &[u32],
    alone: usize,
    cap: usize,
) -> (usize, u64) {
    let (first, rest) = blocks.split_at(alone);
    let mut reading = Reading::new(seg, plan, conceals);
    for &block in first {
        if reading.counted >= cap {
            break;
        }
        reading.matching(block);
    }
    if reading.counted >= cap || rest.is_empty() {
        return (reading.counted, reading.visited);
    }
    let total = AtomicUsize::new(reading.counted);
    let read = shared(rest.len(), |stretches| {
        let mut reading = Reading::new(seg, plan, conceals);
        while total.load(Ordering::Relaxed) < cap
            && let Some(stretch) = stretches.next()
        {
            let before = reading.counted;
            for &block in &rest[stretch] {
                reading.matching(block);
            }
            total.fetch_add(reading.counted - before, Ordering::Relaxed);
        }
        reading.visited
    });
    let read = reading.visited + read.iter().sum::<u64>();
    (total.into_inner(), read)
}
