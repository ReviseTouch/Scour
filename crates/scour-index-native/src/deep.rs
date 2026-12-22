//! A deep page in name, path or extension order, reached instead of walked to.
//!
//! Every segment stores its rows in both orders, so the row at a global offset
//! is a selection across sorted lists: bisect on a key taken from the widest
//! remaining range until the offset falls inside that key's tie group. The walk
//! this replaces built a merge key for every row above the page — 654 ms by
//! name and 1,060 ms by path for the forty rows at offset three million.
//!
//! Only the *where* is decided here. The rows around the cut are handed back
//! unordered and the caller's own comparator orders them, so a tie is broken
//! exactly as the walk breaks it.

use std::collections::HashMap;

use scour_core::SortKey;

use crate::columns::Field;
use crate::extension_order::{Chunk, ExtensionOrder};
use crate::name_order::NameOrder;
use crate::order::PathOrder;
use crate::search::Segment;

/// How many rows sharing one key *and* one second this will gather before
/// leaving the page to the walk. Rows stepped over to fill the page are not
/// counted: a deleted folder is a run of dead positions in path order, cheap
/// to step over and a second's walk to give up on.
const TIE_ROWS: usize = 100_000;

/// Positions between two entries of a rank table.
const STRIDE: usize = 64;

/// What [`reach`] found.
pub(crate) struct Deep {
    /// `(segment, row)` for every row that may be on the page, in no order.
    pub rows: Vec<(u32, u32)>,
    /// How many of those precede the page once they are ordered.
    pub skip: usize,
    /// Live rows in all segments.
    pub total: usize,
    /// Keys read to get here.
    pub read: u64,
}

#[derive(Clone, Copy)]
enum Order<'a> {
    Name(NameOrder<'a>),
    Path(PathOrder<'a>),
    Ext(ExtensionOrder<'a>),
}

impl Order<'_> {
    fn at(self, i: usize) -> Option<u32> {
        match self {
            Order::Name(o) => o.at(i),
            Order::Path(o) => o.at(i),
            Order::Ext(o) => o.at(i),
        }
    }

    /// The row at every position of `from..to`, in order. The extension order
    /// decodes a chunk of thirty-two to read one position, so a run of them
    /// keeps the chunk.
    fn each(self, from: usize, to: usize, mut f: impl FnMut(usize, Option<u32>)) {
        match self {
            Order::Ext(o) => {
                let mut chunk = Chunk::default();
                for i in from..to {
                    f(i, chunk.at(&o, i));
                }
            }
            _ => {
                for i in from..to {
                    f(i, self.at(i));
                }
            }
        }
    }
}

/// Whether a row is shown: alive, and not under a removal that is waiting for
/// the next commit. `hide` is asked only of segments `hides` names.
struct Shown<'h> {
    hide: &'h (dyn Fn(usize, usize) -> bool + Sync),
    hides: &'h [bool],
}

impl Shown<'_> {
    fn row(&self, s: usize, seg: &Segment<'_>, row: usize) -> bool {
        seg.is_alive(row) && !(self.hides[s] && (self.hide)(s, row))
    }
}

/// Live rows before each position of a stored order. Built per request: one a
/// deletion stale pages from the wrong place.
#[derive(Debug)]
pub(crate) struct Rank {
    prefix: Vec<u32>,
    total: usize,
    all_live: bool,
}

impl Rank {
    fn build(
        seg: &Segment<'_>,
        s: usize,
        shown: &Shown<'_>,
        order: Order<'_>,
        rows: usize,
    ) -> Rank {
        let live: usize = seg.alive.iter().map(|b| b.count_ones() as usize).sum();
        if !shown.hides[s] && (seg.alive.is_empty() || live == rows) {
            return Rank {
                prefix: Vec::new(),
                total: rows,
                all_live: true,
            };
        }
        let strides = rows.div_ceil(STRIDE);
        let threads = crate::search::search_threads();
        if rows < 262_144 || threads <= 1 {
            let mut prefix = Vec::with_capacity(strides);
            let mut running = 0u32;
            order.each(0, rows, |i, row| {
                if i % STRIDE == 0 {
                    prefix.push(running);
                }
                if row.is_some_and(|row| shown.row(s, seg, row as usize)) {
                    running += 1;
                }
            });
            return Rank {
                prefix,
                total: running as usize,
                all_live: false,
            };
        }
        let mut prefix = vec![0u32; strides];
        let per = strides.div_ceil(threads).max(1);
        let totals: Vec<u32> = std::thread::scope(|scope| {
            let tasks: Vec<_> = prefix
                .chunks_mut(per)
                .enumerate()
                .map(|(k, slice)| {
                    let from = k * per * STRIDE;
                    let to = (from + slice.len() * STRIDE).min(rows);
                    scope.spawn(move || {
                        let mut local = 0u32;
                        order.each(from, to, |i, row| {
                            if i % STRIDE == 0 {
                                slice[(i - from) / STRIDE] = local;
                            }
                            if row.is_some_and(|row| shown.row(s, seg, row as usize)) {
                                local += 1;
                            }
                        });
                        local
                    })
                })
                .collect();
            tasks
                .into_iter()
                .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                .collect()
        });
        let mut base = 0u32;
        for (slice, sum) in prefix.chunks_mut(per).zip(totals) {
            if base != 0 {
                for v in slice.iter_mut() {
                    *v += base;
                }
            }
            base += sum;
        }
        Rank {
            prefix,
            total: base as usize,
            all_live: false,
        }
    }

    /// Live rows among the positions before `at`.
    fn upto(
        &self,
        seg: &Segment<'_>,
        s: usize,
        shown: &Shown<'_>,
        order: Order<'_>,
        at: usize,
    ) -> usize {
        if self.all_live {
            return at;
        }
        let entry = at / STRIDE;
        let Some(&base) = self.prefix.get(entry) else {
            return self.total;
        };
        let mut live = 0usize;
        order.each(entry * STRIDE, at, |_, row| {
            live += usize::from(row.is_some_and(|row| shown.row(s, seg, row as usize)));
        });
        base as usize + live
    }
}

/// Reads the key a position sorts by, as the order's build compared it.
struct Keys<'a, 's> {
    views: &'s [Segment<'a>],
    orders: Vec<Order<'a>>,
    dirs: HashMap<(usize, u32), String>,
    scratch: Vec<u8>,
    read: u64,
    /// A key that could not be read: the answer is then the walk's to give.
    bad: bool,
}

impl Keys<'_, '_> {
    fn fill(&mut self, seg: usize, at: usize, out: &mut Vec<u8>) {
        out.clear();
        self.read += 1;
        let view = &self.views[seg];
        let Some(row) = self.orders[seg].at(at).map(|row| row as usize) else {
            self.bad = true;
            return;
        };
        match self.orders[seg] {
            Order::Name(_) => match view.folded.get(row) {
                Some(name) => out.extend_from_slice(name.as_bytes()),
                None => self.bad = true,
            },
            // The key the walk compares last, `compare_extensions`: complete,
            // where its sort value is only the head.
            Order::Ext(_) => match view.folded.get(row) {
                Some(name) => out.extend_from_slice(crate::search::folded_extension(
                    view,
                    row,
                    name.as_bytes(),
                )),
                None => self.bad = true,
            },
            Order::Path(_) => {
                let Some(name) = view.names.get(row) else {
                    self.bad = true;
                    return;
                };
                let id = view.dir_id(row);
                let dir = self
                    .dirs
                    .entry((seg, id))
                    .or_insert_with(|| view.dirs.get(id).unwrap_or_default());
                match dir.as_str() {
                    "" => {}
                    "/" => out.push(b'/'),
                    d => {
                        out.extend_from_slice(d.as_bytes());
                        out.push(b'/');
                    }
                }
                out.extend_from_slice(name.as_bytes());
            }
        }
    }

    fn cmp(&mut self, seg: usize, at: usize, with: &[u8]) -> std::cmp::Ordering {
        let mut scratch = std::mem::take(&mut self.scratch);
        self.fill(seg, at, &mut scratch);
        let o = scratch.as_slice().cmp(with);
        self.scratch = scratch;
        o
    }
}

/// The first position in `lo..hi` for which `before` is false.
fn bound(mut lo: usize, mut hi: usize, mut before: impl FnMut(usize) -> bool) -> usize {
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if before(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The stored order of every segment, or `None` when one is without it.
fn orders_of<'a>(views: &[Segment<'a>], sort: SortKey) -> Option<Vec<Order<'a>>> {
    views
        .iter()
        .map(|seg| {
            let rows = seg.rows();
            match sort {
                SortKey::Name => seg.norder.filter(|o| o.rows() == rows).map(Order::Name),
                SortKey::Path => seg.porder.filter(|o| o.rows() == rows).map(Order::Path),
                SortKey::Ext => seg.eorder.filter(|o| o.rows() == rows).map(Order::Ext),
                _ => None,
            }
        })
        .collect()
}

/// The rows shown before each stride of every segment's order, for [`reach`]:
/// the part of a page that reads the whole order, so the part worth keeping.
pub(crate) fn ranks(
    views: &[Segment<'_>],
    sort: SortKey,
    hide: &(dyn Fn(usize, usize) -> bool + Sync),
    hides: &[bool],
) -> Option<Vec<Rank>> {
    let shown = Shown { hide, hides };
    let orders = orders_of(views, sort)?;
    Some(
        (0..views.len())
            .map(|s| Rank::build(&views[s], s, &shown, orders[s], views[s].rows()))
            .collect(),
    )
}

/// The rows around `offset` in `sort` order over every shown row, or `None`
/// for a shape this cannot answer: another order, a segment written without the
/// stored order, or more rows sharing one key and one second than to gather.
/// `hide(segment, row)` is a removal not yet committed, asked only of the
/// segments `hides` marks: without it a page asked in the second between a
/// deletion and its commit was walked to, 1.1 s and 2 GB at three million rows
/// by path.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reach(
    views: &[Segment<'_>],
    sort: SortKey,
    descending: bool,
    offset: usize,
    limit: usize,
    hide: &(dyn Fn(usize, usize) -> bool + Sync),
    hides: &[bool],
    ranks: &[Rank],
) -> Option<Deep> {
    let shown = Shown { hide, hides };
    let orders = orders_of(views, sort)?;
    let n = views.len();
    let total: usize = ranks.iter().map(|r| r.total).sum();
    if offset >= total {
        return Some(Deep {
            rows: Vec::new(),
            skip: 0,
            total,
            read: 0,
        });
    }
    let mut keys = Keys {
        views,
        orders: orders.clone(),
        dirs: HashMap::new(),
        scratch: Vec::new(),
        read: 0,
        bad: false,
    };
    let upto = |s: usize, at: usize| ranks[s].upto(&views[s], s, &shown, orders[s], at);

    // The same row counted from the ascending end.
    let target = if descending {
        total - 1 - offset
    } else {
        offset
    };
    // What is left of each segment: positions below `lo` sort before the row
    // looked for, positions from `hi` on sort after it.
    let mut lo = vec![0usize; n];
    let mut hi: Vec<usize> = views.iter().map(Segment::rows).collect();
    let mut pivot = Vec::new();
    let mut first = vec![0usize; n];
    let mut past = vec![0usize; n];
    let (below, upto_group) = loop {
        let widest = (0..n).max_by_key(|&s| hi[s] - lo[s])?;
        if hi[widest] == lo[widest] {
            return None;
        }
        let mid = lo[widest] + (hi[widest] - lo[widest]) / 2;
        keys.fill(widest, mid, &mut pivot);
        let (mut below, mut upto_group) = (0usize, 0usize);
        for s in 0..n {
            first[s] = bound(lo[s], hi[s], |i| keys.cmp(s, i, &pivot).is_lt());
            past[s] = bound(first[s], hi[s], |i| keys.cmp(s, i, &pivot).is_le());
            below += upto(s, first[s]);
            upto_group += upto(s, past[s]);
        }
        if keys.bad {
            return None;
        }
        if target < below {
            hi.copy_from_slice(&first);
        } else if target >= upto_group {
            lo.copy_from_slice(&past);
        } else {
            break (below, upto_group);
        }
    };

    // Rows of the group that precede the page. The order inside a group is the
    // same both ways — newest first, then path — so only where the group sits
    // depends on the direction.
    let skip = if descending {
        upto_group - 1 - target
    } else {
        target - below
    };

    // **Inside the group, by date.** In every segment a group's positions run
    // in row order, and rows are stored newest first, so the dates fall along
    // it: the second the page begins in is a bisection, and only that second's
    // rows are gathered. Gathering the whole group instead gave up past a
    // hundred thousand rows — every common extension, and the commonest names —
    // and the walk then took 0.8 to 1.2 s.
    let misread = std::cell::Cell::new(false);
    let mtime = |s: usize, at: usize| -> i64 {
        match orders[s].at(at) {
            Some(row) => views[s].num_of(Field::Mtime, row as usize),
            None => {
                misread.set(true);
                i64::MIN
            }
        }
    };
    // The first position of the group with a date not after `t`.
    let cut = |s: usize, t: i64| bound(first[s], past[s], |i| mtime(s, i) > t);
    let newer = |t: i64| -> usize { (0..n).map(|s| upto(s, cut(s, t)) - upto(s, first[s])).sum() };
    let (mut low, mut high) = (i64::MAX, i64::MIN);
    for s in 0..n {
        if past[s] > first[s] {
            high = high.max(mtime(s, first[s]));
            low = low.min(mtime(s, past[s] - 1));
        }
    }
    if low > high {
        return None;
    }
    while low < high {
        let mid = low + ((i128::from(high) - i128::from(low)) / 2) as i64;
        if newer(mid) <= skip {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let when = high;
    let skip = skip.checked_sub(newer(when))?;
    let from: Vec<usize> = (0..n).map(|s| cut(s, when)).collect();
    let to: Vec<usize> = (0..n)
        .map(|s| bound(from[s], past[s], |i| mtime(s, i) >= when))
        .collect();
    if misread.get() || (0..n).map(|s| to[s] - from[s]).sum::<usize>() > TIE_ROWS {
        return None;
    }

    let mut rows: Vec<(u32, u32)> = Vec::new();
    let take = |rows: &mut Vec<(u32, u32)>, s: usize, at: usize| -> bool {
        match orders[s].at(at) {
            Some(row) if shown.row(s, &views[s], row as usize) => {
                rows.push((s as u32, row));
                true
            }
            _ => false,
        }
    };
    for s in 0..n {
        for at in from[s]..to[s] {
            take(&mut rows, s, at);
        }
    }
    // The page may run on past that second. Each segment's next `limit` shown
    // rows in the order asked hold everything it can reach: a row beyond them
    // has `limit` rows of its own segment before it.
    let mut key = Vec::new();
    for s in 0..n {
        let mut taken = 0usize;
        // Ascending, the order asked is the stored one from here on.
        let end = if descending { past[s] } else { views[s].rows() };
        let mut at = to[s];
        while taken < limit && at < end {
            taken += usize::from(take(&mut rows, s, at));
            at += 1;
        }
        if !descending {
            continue;
        }
        // Descending, what comes next is stored *before* this group, a group at
        // a time, each read from its start. Stepping back takes whole groups;
        // the one the step stops inside is read from its start instead of
        // finished, which for a group of a million was the walk's price. Rows
        // taken twice over would be on the page twice, so the two halves meet.
        let mut at = first[s];
        while taken < limit && at > 0 {
            at -= 1;
            taken += usize::from(take(&mut rows, s, at));
        }
        if at == 0 || at == first[s] {
            continue;
        }
        // Back from `at` by doubling steps while the key holds, then bisected.
        keys.fill(s, at, &mut key);
        let (mut lo, mut hi, mut step) = (0usize, at, 1usize);
        while let Some(p) = hi.checked_sub(step) {
            if keys.cmp(s, p, &key).is_ne() {
                lo = p + 1;
                break;
            }
            hi = p;
            step *= 2;
        }
        let start = bound(lo, hi, |i| keys.cmp(s, i, &key).is_lt());
        let mut taken = 0usize;
        for i in start..at {
            if taken >= limit {
                break;
            }
            taken += usize::from(take(&mut rows, s, i));
        }
    }
    if keys.bad {
        return None;
    }
    Some(Deep {
        rows,
        skip,
        total,
        read: keys.read,
    })
}
