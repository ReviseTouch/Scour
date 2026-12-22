//! Which rows the last deep page's query matched, kept for the page after it.
//!
//! A page deep in a filtered list tests every candidate row to know where it
//! starts, and the next page tested them all again: 13 to 56 ms a page over 8.6
//! million rows, all the way down a scroll.

use super::*;
use crate::matched::Matched;
use crate::numeric_deep::Histogram;
use crate::search::Segment;
use scour_core::{Ast, PrefixSet, SortKey};
use std::sync::Arc;

/// A query's matching rows, one bit each, and what an order made of them. A bit
/// a row, four bytes per 64 rows for a text order and 2 MB for a numeric one.
#[derive(Debug)]
pub(super) struct Matching {
    query: Ast,
    /// Every segment and how many rows it had lost: any difference is another set.
    segments: Vec<(u64, u64)>,
    hidden: Arc<PrefixSet>,
    pub(super) bits: Vec<Vec<u8>>,
    /// Rows tested to make it; a page that only reads it tested none.
    visited: std::sync::atomic::AtomicU64,
    ranks: parking_lot::Mutex<Option<(SortKey, Arc<Vec<crate::deep::Rank>>)>>,
    histogram: parking_lot::Mutex<Option<(Order, Arc<Histogram>)>>,
}

/// A numeric order, with the folder tables it was read under: a folder sorts by
/// its own column until its table is built, and by what is in it after.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Order {
    pub(super) sort: SortKey,
    pub(super) descending: bool,
    pub(super) folders: Vec<Option<u64>>,
}

fn stamps(of: &Snapshot) -> Vec<(u64, u64)> {
    of.segments.iter().map(|s| (s.number, s.deaths())).collect()
}

impl Matching {
    fn is_for(&self, query: &Ast, of: &Snapshot) -> bool {
        self.query == *query
            && (Arc::ptr_eq(&self.hidden, &of.hidden_prefixes)
                || self.hidden.is_empty() && of.hidden_prefixes.is_empty())
            && self.segments == stamps(of)
    }

    pub(super) fn build(
        query: &Ast,
        of: &Snapshot,
        views: &[Segment<'_>],
        plans: &[Plan],
        blocks: &[Vec<u32>],
    ) -> Matching {
        let mut visited = 0;
        let mut bits = Vec::with_capacity(views.len());
        for ((seg, plan), blocks) in views.iter().zip(plans).zip(blocks) {
            let doomed = Doomed::new(seg, &of.hidden_prefixes);
            let found = Matched::build(seg, plan, blocks, !doomed.is_empty(), &|row| {
                doomed.takes(seg, row, seg.dir_id(row))
            });
            visited += found.visited;
            bits.push(found.bits);
        }
        Matching {
            query: query.clone(),
            segments: stamps(of),
            hidden: Arc::clone(&of.hidden_prefixes),
            bits,
            visited: visited.into(),
            ranks: Default::default(),
            histogram: Default::default(),
        }
    }

    /// The rows tested since the last page that asked.
    pub(super) fn visited(&self) -> u64 {
        self.visited.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn hides(&self, segment: usize, row: usize) -> bool {
        self.bits[segment].get(row / 8).copied().unwrap_or(0) & (1 << (row % 8)) == 0
    }

    /// Matching rows before each stretch of a stored text order.
    pub(super) fn ranks(
        &self,
        sort: SortKey,
        views: &[Segment<'_>],
    ) -> Option<Arc<Vec<crate::deep::Rank>>> {
        let mut kept = self.ranks.lock();
        if let Some((_, ranks)) = kept.as_ref().filter(|(s, _)| *s == sort) {
            return Some(Arc::clone(ranks));
        }
        let hides = vec![true; views.len()];
        let ranks = crate::deep::ranks(views, sort, &|s, row| self.hides(s, row), &hides)?;
        let ranks = Arc::new(ranks);
        *kept = Some((sort, Arc::clone(&ranks)));
        Some(ranks)
    }

    /// How the matching rows fall over the values of a numeric order.
    pub(super) fn histogram(
        &self,
        order: Order,
        make: impl FnOnce() -> Histogram,
    ) -> Arc<Histogram> {
        let mut kept = self.histogram.lock();
        if let Some((_, histogram)) = kept.as_ref().filter(|(o, _)| *o == order) {
            return Arc::clone(histogram);
        }
        let made = Arc::new(make());
        *kept = Some((order, Arc::clone(&made)));
        made
    }
}

impl NativeIndex {
    /// The kept rows of this very query over these very segments.
    pub(super) fn kept_matching(&self, query: &Ast, of: &Snapshot) -> Option<Arc<Matching>> {
        let kept = self.matching.lock();
        kept.as_ref()
            .filter(|m| m.is_for(query, of))
            .map(Arc::clone)
    }

    pub(super) fn keep_matching(&self, made: Matching) -> Arc<Matching> {
        let made = Arc::new(made);
        *self.matching.lock() = Some(Arc::clone(&made));
        made
    }
}
