//! A page of one segment: what is asked for, and how its rows are gone through.

use super::*;
use crate::columns::{BLOCK, Field};
use crate::parts::{Stretches, on_threads, search_threads, worth_sharing};
use scour_core::{Hit, SortKey};
use std::cell::LazyCell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// What a search asks for, and what it is allowed to spend. `count_cap` bounds the
/// walk **only once the page has been decided**, which a keyed text order never
/// reaches — there it bounds the total alone. Letting it stop the selection
/// returned "the largest forty among the five hundred newest".
#[derive(Debug, Clone, Copy)]
pub struct Wanted {
    pub sort: SortKey,
    pub descending: bool,
    pub offset: usize,
    pub limit: usize,
    /// Stop counting matches here.
    pub count_cap: usize,
    /// Answer with [`Found::ranked`] instead of [`Found::hits`], for a caller with
    /// several segments to merge: it decides the page and builds only that.
    pub rank_only: bool,
}

/// A candidate row, ordered but not built.
#[derive(Debug, Clone)]
pub struct Ranked {
    pub key: SortValue,
    /// What breaks a tie on the key, the same way [`sort_hits`] breaks it.
    pub mtime: i64,
    pub row: u32,
}

#[derive(Debug, Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// Set instead of `hits` when [`Wanted::rank_only`] was asked for.
    pub ranked: Vec<Ranked>,
    pub total: u64,
    pub capped: bool,
    /// Whether the walk was able to stop early. Two ways and no others: the
    /// stored order has a page and a believable total, or a numeric order's
    /// unopened blocks cannot reach the page.
    pub early_exit: bool,
    pub rows_visited: u64,
    /// Rows built into a `Hit` — the expensive part, since each reconstructs a
    /// front-coded path.
    pub rows_built: u64,
}

/// Whether a row that matches must not be shown: a removal disappears from
/// searches at once, while erasing it from a segment waits for the next commit.
pub type Veto<'a> = dyn Fn(&Segment<'_>, usize) -> bool + Sync + 'a;

/// Walk the segment and answer.
pub fn run(seg: &Segment<'_>, plan: &Plan, want: Wanted) -> Found {
    run_with(seg, plan, want, None, &[])
}

/// The same walk under a [`Veto`], asked *after* the query accepts a row, being
/// the dearer of the two.
pub fn run_with(
    seg: &Segment<'_>,
    plan: &Plan,
    want: Wanted,
    conceals: Option<&Veto<'_>>,
    // What each directory row has under it, by row, sorted — see `sizes.rs`.
    // **Only `sort:size` reads it**, and only for directory rows. Empty means the
    // caller has not built it, and a folder then sorts by its own `Size` column.
    folders: &[(u32, i64)],
) -> Found {
    let need = want.offset + want.limit;
    let blocks = LazyCell::new(|| blocks_worth_opening(seg, plan));
    let alone = |shares: bool| match shares && worth_sharing(blocks.len()) {
        true => (blocks.len() / ALONE_SHARE).min(ALONE_MOST),
        false => blocks.len(),
    };
    let count = || count_in(seg, plan, conceals, &blocks, alone(true), want.count_cap);
    if need == 0 {
        let (total, read) = count();
        return Found {
            total: total.min(want.count_cap) as u64,
            capped: total >= want.count_cap,
            early_exit: total >= want.count_cap,
            rows_visited: read,
            ..Found::default()
        };
    }
    if let Some(order) = stream::Order::of(seg, want.sort) {
        let tries = match plan.is_empty() {
            true => usize::MAX,
            false => stream::tries(seg, plan, need, blocks.len()),
        };
        if let Some(front) = order.front(seg, plan, conceals, want, tries) {
            // It stops at the page. Counting on in that order is a read at random
            // for every row, where a count takes them as they lie.
            let (total, read) = match front.ended || front.rows.len() >= want.count_cap {
                true => (front.rows.len(), 0),
                false => count(),
            };
            let found = Found {
                total: total as u64,
                early_exit: !front.ended,
                rows_visited: front.visited + read,
                ..Found::default()
            };
            let keyed = |&row: &u32| (merge_key(seg, row as usize, want.sort), row);
            return found.given(seg, &want, &[], front.rows.iter().map(keyed).collect());
        }
    }
    let mut walk = Walk::new(seg, plan, want, conceals, folders);
    // Not for hits, which the merge does not take.
    let left = walk.begin(&blocks, alone(want.rank_only));
    let (page, counted) = (walk.page.another(), walk.reading.counted);
    let first = walk.found();
    if left.is_empty() {
        return first;
    }
    let oldest = want.sort == SortKey::Modified && !want.descending;
    let stretches = Stretches::of(left.len(), oldest);
    let total = AtomicUsize::new(counted);
    let parts = on_threads(search_threads(), || {
        let mut walk = Walk::new(seg, plan, want, conceals, folders);
        walk.page = page.another();
        while let Some(stretch) = stretches.next() {
            let own = walk.reading.counted;
            walk.elsewhere = total.load(Ordering::Relaxed) - own;
            if !walk.on(&left[stretch]) {
                break;
            }
            total.fetch_add(walk.reading.counted - own, Ordering::Relaxed);
        }
        walk.found()
    });
    first.with(parts, want.count_cap as u64)
}

/// What one thread reads of a long walk before others are started, as a share of
/// its blocks and at the most: where matches are common the page and the count
/// are both found there.
const ALONE_SHARE: usize = 16;
const ALONE_MOST: usize = 1_024;

impl Found {
    /// This and what was found in parts beside it. Each held a page of its own;
    /// the caller's merge orders them, as it does the segments.
    fn with(mut self, parts: Vec<Found>, cap: u64) -> Found {
        self.early_exit = parts.iter().any(|p| p.early_exit);
        for part in parts {
            self.total += part.total;
            self.rows_visited += part.rows_visited;
            self.ranked.extend(part.ranked);
        }
        self.capped = self.total >= cap;
        self.total = self.total.min(cap);
        self
    }

    /// The page as the caller asked for it: keys and row numbers, for one with
    /// other segments to merge this with, or rows. **Building one reconstructs
    /// its path**, the expensive part, and a merge throws away all but the page:
    /// 401,438 paths for sixty, 1.43 s.
    pub(super) fn given(
        mut self,
        seg: &Segment<'_>,
        want: &Wanted,
        terms: &[Needle],
        keyed: Vec<(SortValue, u32)>,
    ) -> Found {
        let cap = want.count_cap as u64;
        (self.capped, self.total) = (self.total >= cap, self.total.min(cap));
        if want.rank_only {
            let ranked = keyed.into_iter().map(|(key, row)| Ranked {
                key,
                mtime: seg.num(Field::Mtime, row as usize),
                row,
            });
            self.ranked = ranked.collect();
            return self;
        }
        self.rows_built = keyed.len() as u64;
        let hit = |&(_, row): &(SortValue, u32)| {
            let row = row as usize;
            seg.names.get(row).map(|name| seg.hit(row, &name))
        };
        let mut hits: Vec<Hit> = keyed.iter().filter_map(hit).collect();
        let terms: Vec<_> = terms.iter().map(|t| t.folded()).collect();
        let terms: Vec<_> = terms.iter().map(|t| String::from_utf8_lossy(t)).collect();
        let terms: Vec<&str> = terms.iter().map(|t| &**t).collect();
        sort_hits(&mut hits, want.sort, want.descending, &terms);
        self.hits = hits
            .into_iter()
            .skip(want.offset)
            .take(want.limit)
            .collect();
        self
    }
}

/// Every matching row of one segment, narrowed the same way a search is, for the
/// questions about the whole matching set rather than a page of it. `f` is given
/// the row; a caller that wants the name reads it. False if `f` stopped it.
pub fn walk_matches(seg: &Segment<'_>, plan: &Plan, mut f: impl FnMut(usize) -> bool) -> bool {
    let mut sieve = Sieve::new(seg, plan);
    for &block in &blocks_worth_opening(seg, plan) {
        let mut found = sieve.matching(block as usize);
        while found != 0 {
            let i = found.trailing_zeros() as usize;
            found &= found - 1;
            if !f(block as usize * BLOCK + i) {
                return false;
            }
        }
    }
    true
}
