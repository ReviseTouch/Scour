//! Walking a segment's rows for a page: in parts, on threads, by the order
//! asked for.

use super::*;
use crate::columns::{BLOCK, Field};
use crate::matched::without;
use crate::parts::{Stretches, on_threads, search_threads, shared, worth_sharing};
use scour_core::{Hit, SortKey};
use std::cell::Cell;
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
    if need == 0 {
        let blocks = blocks_worth_opening(seg, plan);
        let (total, read) = count_in(seg, plan, conceals, &blocks, want.count_cap);
        return Found {
            total: total.min(want.count_cap) as u64,
            capped: total >= want.count_cap,
            early_exit: total >= want.count_cap,
            rows_visited: read,
            ..Found::default()
        };
    }
    /* **A stored text or path order under a query that reads names**, tried
     * first where it can pay: each position costs a name read from its block's
     * start, so it wins only when matches are common, and is given up for the
     * ordinary walk after a budget. `e` sorted by name was 223 ms of reading
     * every name on 4.5 M rows to keep two hundred. */
    let budget = need.saturating_mul(NAMED_STREAM_TRIES);
    if plan.needs_name()
        && matches!(want.sort, SortKey::Name | SortKey::Path | SortKey::Ext)
        && budget <= seg.rows() / NAMED_STREAM_SHARE
        && let Some(found) =
            walk_segment(seg, plan, want, conceals, folders, Some(budget), None, None)
    {
        return found;
    }
    /* **A walk of most of a large segment is made in parts, a thread each.**
     * Nothing but the walk itself knows it is one, so it is asked to hand its
     * blocks back rather than walk them. Not for hits, which the merge does not
     * take. */
    let mut split: Option<Vec<u32>> = None;
    if let Some(found) = walk_segment(
        seg,
        plan,
        want,
        conceals,
        folders,
        None,
        None,
        want.rank_only.then_some(&mut split),
    ) {
        return found;
    }
    let blocks = split.expect("a walk with no budget answers or splits");
    in_parts(seg, plan, want, conceals, folders, &blocks)
}

/// How many rows of these blocks match, and how many were looked at: all of
/// them, or enough to say there are `cap`. A common term has that many in the
/// first few blocks, so those are counted before any thread is started.
fn count_in(
    seg: &Segment<'_>,
    plan: &Plan,
    conceals: Option<&Veto<'_>>,
    blocks: &[u32],
    cap: usize,
) -> (usize, u64) {
    let count = |sieve: &mut Sieve<'_, '_>, block: u32| {
        let from = block as usize * BLOCK;
        let mut found = sieve.matching(block as usize);
        if let Some(hides) = conceals {
            found = without(found, |i| hides(seg, from + i));
        }
        let read = seg.rows().saturating_sub(from).min(BLOCK);
        (found.count_ones() as usize, read as u64)
    };
    let (first, rest) = blocks.split_at(match worth_sharing(blocks.len()) {
        true => blocks.len() / SPLIT_AFTER,
        false => blocks.len(),
    });
    let (mut total, mut visited) = (0usize, 0u64);
    let mut sieve = Sieve::new(seg, plan);
    for &block in first {
        if total >= cap {
            break;
        }
        let (found, read) = count(&mut sieve, block);
        total += found;
        visited += read;
    }
    if total >= cap || rest.is_empty() {
        return (total, visited);
    }
    let total = AtomicUsize::new(total);
    let read = shared(rest.len(), |stretches| {
        let mut sieve = Sieve::new(seg, plan);
        let mut visited = 0u64;
        while total.load(Ordering::Relaxed) < cap
            && let Some(stretch) = stretches.next()
        {
            let mut found = 0;
            for &block in &rest[stretch] {
                let (more, read) = count(&mut sieve, block);
                found += more;
                visited += read;
            }
            total.fetch_add(found, Ordering::Relaxed);
        }
        visited
    });
    (total.into_inner(), visited + read.iter().sum::<u64>())
}

/// The share of its blocks a stored-order walk reads before it asks to be
/// split: where matches are common the page and the count are both found
/// there, and where they are rare a sixteenth is what was wasted.
const SPLIT_AFTER: usize = 16;

/// One walk made as several, over stretches of its candidate blocks. Each part
/// keeps its own page of candidates and its own count; the caller's merge
/// orders what they hand back, as it orders the segments.
fn in_parts(
    seg: &Segment<'_>,
    plan: &Plan,
    want: Wanted,
    conceals: Option<&Veto<'_>>,
    folders: &[(u32, i64)],
    blocks: &[u32],
) -> Found {
    let backwards = want.sort == SortKey::Modified && !want.descending;
    let stretches = Stretches::of(blocks.len(), backwards);
    let parts: Vec<Found> = on_threads(search_threads(), || {
        let part = Some((blocks, &stretches));
        walk_segment(seg, plan, want, conceals, folders, None, part, None)
            .expect("a part of a walk always answers")
    });
    let counted: u64 = parts.iter().map(|p| p.total).sum();
    Found {
        total: counted.min(want.count_cap as u64),
        capped: counted >= want.count_cap as u64,
        early_exit: parts.iter().all(|p| p.early_exit),
        rows_visited: parts.iter().map(|p| p.rows_visited).sum(),
        ranked: parts.into_iter().flat_map(|p| p.ranked).collect(),
        ..Found::default()
    }
}

/// Positions a name-reading stream may look at per row the page needs: it
/// succeeds when one name in sixteen matches. The count is not its to make.
const NAMED_STREAM_TRIES: usize = 16;

/// The most of a segment such a stream may read before giving up, as a share:
/// a name read at random costs about four read in order, so a thirty-second of
/// the rows wasted is an eighth of the walk it falls back to.
const NAMED_STREAM_SHARE: usize = 32;

/// [`run_with`]'s walk. With `named`, a stored order is streamed even though the
/// query reads names, for at most that many positions; `None` if they run out.
fn walk_segment(
    seg: &Segment<'_>,
    plan: &Plan,
    want: Wanted,
    conceals: Option<&Veto<'_>>,
    folders: &[(u32, i64)],
    named: Option<usize>,
    // Where the candidate blocks come from instead of the plan: a walk being
    // made in parts. Never streamed, a stream reading no blocks.
    part: Option<(&[u32], &Stretches)>,
    // Where to leave the candidate blocks, returning `None`, if this turns out
    // to be a walk worth making in parts. See [`in_parts`].
    split: Option<&mut Option<Vec<u32>>>,
) -> Option<Found> {
    // A name-reading query streams only when asked to, and then reads the name.
    let streams_names = named.is_some();
    let reads_names = plan.needs_name();
    // A `Cell` rather than a plain counter because the block loop below reads it
    // while the closure that increments it is alive.
    let counted = Cell::new(0usize);
    let mut visited = 0u64;
    // Row numbers, not rows: four bytes each until the page is decided.
    let mut kept: Vec<u32> = Vec::new();
    /* **A page's worth of candidates, not a corpus's.** Materialising each match
     * to sort it measured 16.5 ms, and one `SortValue` per match at 2,234,583
     * entries was ~90 MB — 559 MB of peak RSS sorted by path. */
    let mut keyed: Vec<(SortValue, u32)> = Vec::new();
    /* The worst row the page holds, in key space, as of the last trim: no stored
     * number bounds a name, so no *block* can be skipped, but the row in hand can.
     * `None` under [`zone_order`], where `worst` carries the same boundary. */
    let mut bar: Option<(SortValue, u32)> = None;
    /* The key of the row being looked at, refilled rather than rebuilt: ordering
     * by path builds a string a row, and only a row that beats `bar` is copied
     * out of this buffer. */
    let mut scratch = SortValue::Num(0);
    /* Directories already rebuilt, for the one ordering that asks per row.
    See `DirPaths`. */
    let mut dir_paths = DirPaths::default();

    let score_terms: Vec<Needle> = if want.sort == SortKey::Relevance {
        plan.score_terms()
    } else {
        Vec::new()
    };

    // The one order the row layout already satisfies; everything else has to see
    // every match first. Relevance with nothing to score is that same order, and
    // it is what a window shows on opening: 121 ms of full scan before this line.
    let stored_forward = (want.sort == SortKey::Modified && want.descending)
        // With nothing to score, both relevance directions are one equal-key
        // group: direction reverses only the primary key, and the tie order stays
        // newest-first then path-first, which is the stored row order.
        || (want.sort == SortKey::Relevance && score_terms.is_empty());

    // How many rows the page can possibly reach. Zero is a count and nothing
    // else, which several decisions below turn on.
    let need = want.offset + want.limit;

    // Which blocks are worth opening at all — the trigram index and the zone map,
    // both of which can only remove. Hoisted above the walk because how much of
    // the segment survived decides whether the path order can be streamed.
    let blocks = match part {
        Some(_) => Vec::new(),
        None => blocks_worth_opening(seg, plan),
    };

    /* **Ordering by path is a stored order too, when the segment has one**: the
     * page is the first `need` positions that are live and match. Two conditions —
     * the walk must not need names, the folded arena having no offsets, and the
     * filters must not have narrowed much, half the blocks surviving bounding the
     * worst case at twice the walk. */
    let n_blocks = seg.rows().div_ceil(BLOCK);
    let path_stream = want.sort == SortKey::Path
        && (!plan.needs_name() || streams_names)
        && seg.porder.is_some_and(|o| o.rows() == seg.rows())
        && part.is_none()
        && blocks.len().saturating_mul(2) >= n_blocks;
    // The name equivalent of `path_stream`, over an order folded at build time as
    // the keyed walk and the merge compare it. A query that reads names stays on
    // the sequential arena walk, whose locality this would discard.
    let name_stream = want.sort == SortKey::Name
        && (!plan.needs_name() || streams_names)
        && seg.norder.is_some_and(|o| o.rows() == seg.rows())
        && part.is_none()
        && blocks.len().saturating_mul(2) >= n_blocks;
    // Extensions have the same grouped tie semantics as names with far fewer
    // primary values; the boundary map keeps descending order from reversing the
    // large ties.
    let extension_stream = want.sort == SortKey::Ext
        && (!plan.needs_name() || streams_names)
        && seg.eorder.is_some_and(|o| o.rows() == seg.rows())
        && part.is_none()
        && blocks.len().saturating_mul(2) >= n_blocks;
    let text_stream = name_stream || extension_stream;
    let position_stream = path_stream || text_stream;
    /* **A streamed order stops at the page and the total is counted apart.**
     * Counting on in stream order is a name read at random per position: `a` by
     * name with a cap of a hundred thousand read every row, 125 ms, where the
     * same count in row order is under a millisecond. Only where names are
     * read: a column read at random is cheap enough to count with. */
    let count_apart = position_stream && reads_names && want.count_cap > need;
    // Asked to stream and unable to: the walk is the caller's to make, who may
    // make it in parts.
    if named.is_some() && !position_stream {
        return None;
    }

    // Whether a row's own name goes into its key. A streamed text order reads
    // none: a name is wanted only for rows that end up as merge candidates.
    let sort_reads_name = !stored_forward
        && !position_stream
        && matches!(want.sort, SortKey::Name | SortKey::Ext | SortKey::Relevance);

    /* **Oldest-first is the same walk backwards**: 60–82 ms against 1,321–2,168 on
     * 2.24 M rows, for a query that reads names as for one that does not — a
     * block's names are found from its own offset, whichever block came before. */
    let backwards = want.sort == SortKey::Modified && !want.descending;
    // A streamed path order belongs here: the rows arrive already in the order
    // asked for, so there is nothing to select and no boundary to keep.
    let stored_order = stored_forward || backwards || position_stream;
    /* The length that triggers the next trim of `keyed`: a page's worth, then
     * twice whatever the trim left, so the amortised cost per row stays
     * constant. */
    let mut trim_at = need;
    /* Is the sort key the whole answer, or only the start of one? Asked here so
     * that the trim and the final selection cannot answer it differently. See
     * [`key_is_exact`]. */
    let exact = key_is_exact(want.sort);
    let done = Cell::new(false);

    /* **A number the rows are not stored in can still stop early**: every block
     * records the minimum and maximum of every column, so the blocks are opened
     * best first. */
    let bounded = !stored_order && sort_field(want.sort).is_some();
    /* The worst row the page currently holds, once it holds a page of them, in
     * the block order's key space where smaller is better — see [`zone_key`].
     * `None` until the page fills, because until then nothing is out of reach. */
    let worst: Cell<Option<(i64, u32)>> = Cell::new(None);
    /* Set when a stored order's page is full and can no longer change. What is
     * left to walk for is the count, which may stop at `count_cap`. Before it is
     * set, the cap must not stop anything: it turned "the largest forty" into
     * "the largest forty among the five hundred newest". */
    let settled = Cell::new(false);
    /* The date the page ends on, once there is a page. A backwards walk yields
     * dates in order but paths *reversed* within a date, and the merge sorts ties
     * by path, so the walk runs to the end of that group and hands all of it over. */
    let mut edge: Option<i64> = None;
    // Both conditions: a page that is decided, and enough counted for the total
    // beside it to be honest. The first alone is what made the engine this
    // replaces report a page and a lie.
    let enough = || {
        let enough = settled.get() && (count_apart || counted.get() >= want.count_cap);
        done.set(done.get() || enough);
        enough
    };

    // One matching row, for a page still being decided.
    let mut place = |row: usize, name: &[u8]| {
        if backwards {
            let when = seg.num(Field::Mtime, row);
            if kept.len() < need {
                kept.push(row as u32);
                if kept.len() == need {
                    edge = Some(when);
                }
            } else if edge == Some(when) {
                // Still inside the group the page ends on. See `edge`.
                kept.push(row as u32);
            } else {
                settled.set(true);
            }
            return;
        }
        if stored_order {
            kept.push(row as u32);
            settled.set(kept.len() >= need);
            return;
        }
        if want.sort == SortKey::Relevance {
            // Only what the page's worst row leaves reachable is scored in full.
            let floor = match &bar {
                Some((SortValue::Num(held), _)) if want.descending => *held,
                _ => i64::MIN,
            };
            let steps = || seg.dirs.steps(seg.dir_id(row));
            match relevance_from(name, &score_terms, floor, steps) {
                Some(score) => scratch = SortValue::Num(score),
                None => return,
            }
        } else {
            sort_value_into(
                &mut scratch,
                seg,
                row,
                name,
                want.sort,
                &score_terms,
                folders,
                &mut dir_paths,
            );
        }
        // Rejected before it is kept, which for a path is before its
        // string is copied out of the buffer it was built in.
        if out_of_page(&bar, &scratch, row as u32, want.descending, exact) {
            return;
        }
        keyed.push((scratch.clone(), row as u32));
        // **A page's worth, not a corpus's.** Throwing rows away is only safe
        // when the key is the whole answer, and an abbreviated name key ties
        // rows that are not equal — `narrow`'s job. One selection per `need`
        // pushes is amortised constant and leaves the boundary at `need - 1`.
        if keyed.len() >= trim_at {
            narrow(&mut keyed, need, want.descending, exact);
            trim_at = keyed.len().saturating_mul(2);
            if bounded {
                if let (SortValue::Num(v), at) = &keyed[need - 1] {
                    worst.set(Some((zone_key(*v, want.descending), *at)));
                }
            } else {
                // **The row gate, and only where the block gate cannot run.**
                // Under `zone_order` the boundary is refreshed every `need`
                // *matches*, and a staler `worst` skips fewer blocks.
                bar = Some(keyed[need - 1].clone());
            }
        }
    };

    // Whether any candidate block was left unopened, which is what
    // [`Found::early_exit`] reports; `enough` sets `done` for the other way out.
    let mut skipped = false;
    // What is left of a name-reading stream's budget; unlimited otherwise.
    let mut tries = named.unwrap_or(usize::MAX);
    let out_of_tries = |tries: &mut usize| {
        if *tries == 0 {
            return true;
        }
        *tries -= 1;
        false
    };
    let grouped_positions = seg
        .norder
        .filter(|_| name_stream)
        .map(GroupedPositions::Name)
        .or_else(|| {
            seg.eorder
                .filter(|_| extension_stream)
                .map(|order| GroupedPositions::Extension(order, Default::default()))
        });
    if position_stream {
        // One row, wherever the order says the next one is.
        let mut visit = |row: usize| -> bool {
            visited += 1;
            if !seg.is_alive(row) {
                return true;
            }
            let name = if reads_names {
                seg.folded.get(row).unwrap_or_default().as_bytes()
            } else {
                b""
            };
            if !plan.accepts(seg, row, name) || conceals.is_some_and(|hides| hides(seg, row)) {
                return true;
            }
            counted.set(counted.get() + 1);
            if !settled.get() {
                place(row, name);
            }
            !enough()
        };
        if let Some(mut positions) = grouped_positions {
            /* Ascending text keys are the position list as written; descending reads
             * primary-key groups from the end but each group forwards. Ties stay
             * newest-first then path-first in both directions. */
            let mut end = positions.rows();
            let mut from = 0;
            while from < end {
                let group = match want.descending {
                    true => match positions.group_at_or_before(end - 1) {
                        Some(start) => start..end,
                        None => break,
                    },
                    false => from..end,
                };
                for i in group.clone() {
                    if out_of_tries(&mut tries) {
                        return None;
                    }
                    let Some(row) = positions.at(i) else {
                        continue;
                    };
                    if !visit(row as usize) {
                        from = end;
                        break;
                    }
                }
                end = group.start;
            }
        } else if let Some(positions) = seg.porder.filter(|_| path_stream) {
            /* **The page is the first `need` positions that survive.** What it gives
             * up is locality — consecutive positions are scattered rows — against not
             * making the read at all: two hundred rows against 2,235,402. The block
             * filters are ignored, soundly: both only remove rows `accepts` rejects. */
            let n = positions.rows();
            for i in 0..n {
                let at = if want.descending { n - 1 - i } else { i };
                if out_of_tries(&mut tries) {
                    return None;
                }
                // A position naming a row this segment does not hold is damage the
                // reader has already refused to pass on.
                let Some(row) = positions.at(at) else {
                    continue;
                };
                if !visit(row as usize) {
                    break;
                }
            }
        }
    } else {
        let mut sieve = Sieve::new(seg, plan);
        // One block, its matches counted together and placed until the page is.
        let mut walk = |block: u32| -> bool {
            let from = block as usize * BLOCK;
            visited += seg.rows().saturating_sub(from).min(BLOCK) as u64;
            let mut found = sieve.matching(block as usize);
            if let Some(hides) = conceals {
                found = without(found, |i| hides(seg, from + i));
            }
            counted.set(counted.get() + found.count_ones() as usize);
            while found != 0 && !settled.get() {
                let i = if backwards {
                    found.ilog2()
                } else {
                    found.trailing_zeros()
                };
                found &= !(1 << i);
                let name = if sort_reads_name {
                    sieve.name(i as usize)
                } else {
                    b""
                };
                place(from + i as usize, name);
            }
            !enough()
        };
        // **Best block first.** The blocks are opened in the order of what their
        // stored maximum — or minimum, ascending — could contribute, and the walk ends
        // when the page's worst row beats everything the next could hold.
        if let Some(field) = sort_field(want.sort).filter(|_| bounded) {
            /* **The ordering is built when it can pay for itself, and not before**: it
             * saves nothing until there is a page for a block to be out of reach *of*,
             * and building it anyway measured 9.6–10.9 ms against 8.6–9.0 on an
             * already-narrow `rapor` sorted by size. */
            let mut order: Vec<(i64, u32)> = Vec::new();
            let mut ordered = false;
            let mut at = 0usize;
            loop {
                if !ordered && worst.get().is_some() {
                    order = zone_order(seg, field, want.descending, &blocks[at..], folders);
                    ordered = true;
                    at = 0;
                }
                let block = if ordered {
                    let Some(&(reach, block)) = order.get(at) else {
                        break;
                    };
                    if out_of_reach(worst.get(), reach, block) {
                        break;
                    }
                    block
                } else {
                    let Some(&block) = blocks.get(at) else {
                        break;
                    };
                    block
                };
                at += 1;
                walk(block);
            }
            let mut left: Vec<u32> = if ordered {
                order[at..].iter().map(|&(_, b)| b).collect()
            } else {
                blocks[at..].to_vec()
            };
            // **The count is a separate obligation, and this is where it is paid.**
            // The page is settled and the total is not, so what is left of the blocks
            // is read for the count alone.
            let short = want.count_cap.saturating_sub(counted.get());
            if short > 0 {
                left.sort_unstable();
                let (more, read) = count_in(seg, plan, conceals, &left, short);
                counted.set(counted.get() + more);
                visited += read;
                skipped = more >= short;
            } else {
                skipped = !left.is_empty();
            }
        }
        // Every other order walks the candidates in row order, or from the far end
        // when the stored order is being read backwards.
        else {
            let mut walk_all = |blocks: &[u32]| match backwards {
                true => blocks.iter().rev().all(|&block| walk(block)),
                false => blocks.iter().all(|&block| walk(block)),
            };
            if let Some((blocks, stretches)) = part {
                while let Some(stretch) = stretches.next()
                    && walk_all(&blocks[stretch])
                {}
            } else if let Some(split) = split.filter(|_| worth_sharing(blocks.len())) {
                // A keyed walk sees every match whatever it finds; the stored order
                // may be done within its first blocks.
                let first = match stored_order {
                    true => blocks.len() / SPLIT_AFTER,
                    false => 0,
                };
                let first = match backwards {
                    true => &blocks[blocks.len() - first..],
                    false => &blocks[..first],
                };
                if first.is_empty() || walk_all(first) {
                    *split = Some(blocks);
                    return None;
                }
            } else {
                walk_all(&blocks);
            }
        }
    }

    let done = done.get() || skipped;
    // A stream that ran out has counted every match; one that stopped at the
    // page has not, and a walk with no page is the count.
    let total = if count_apart && done {
        let (total, read) = count_in(seg, plan, conceals, &blocks, want.count_cap);
        visited += read;
        total
    } else {
        counted.get()
    };
    let (total, capped) = (total.min(want.count_cap) as u64, total >= want.count_cap);

    // The candidates, each with what it sorts by. The stored order needs no
    // selection, but still has to say what it sorts by: whoever merges this
    // segment cannot see the row order. Built for the rows *kept* and no others.
    let ranked: Vec<(SortValue, u32)> = if stored_order {
        kept.iter()
            .map(|&row| {
                // A streamed text order needs a merge key only for the page, so
                // these are random arena reads for `need` rows.
                let name = if text_stream {
                    seg.folded.get(row as usize).unwrap_or_default().as_bytes()
                } else {
                    b""
                };
                (
                    sort_value(
                        seg,
                        row as usize,
                        name,
                        want.sort,
                        &score_terms,
                        folders,
                        &mut dir_paths,
                    ),
                    row,
                )
            })
            .collect()
    } else {
        // The last of the trims the walk has been making all along, and the
        // only one on a buffer that never reached `trim_at`.
        narrow(&mut keyed, need, want.descending, exact);
        keyed
    };

    // **Keys and row numbers, for a caller with other segments to merge this
    // with.** Building a row reconstructs its front-coded path, and the merge
    // throws away all but the page: 401,438 paths for sixty, 1.43 s.
    if want.rank_only {
        return Some(Found {
            ranked: ranked
                .into_iter()
                .map(|(key, row)| Ranked {
                    key,
                    // The merge's second key, matching `sort_hits`. One column
                    // read a candidate, and only for candidates.
                    mtime: seg.num(Field::Mtime, row as usize),
                    row,
                })
                .collect(),
            total,
            capped,
            early_exit: done,
            rows_visited: visited,
            ..Found::default()
        });
    }
    kept = ranked.into_iter().map(|(_, row)| row).collect();

    // Materialise. Only now, and only what can appear: reading a row means
    // building its path, which is the expensive part of the whole operation.
    let rows_built = kept.len() as u64;
    let mut hits: Vec<Hit> = kept
        .into_iter()
        .filter_map(|row| {
            let row = row as usize;
            seg.names.get(row).map(|n| seg.hit(row, &n))
        })
        .collect();
    // **And the backwards walk sorts too**: its rows arrive in date order with the
    // paths reversed inside a date, and `kept` is a page and a tie group. **So
    // does a streamed path order**, where two rows can spell the same path.
    if !stored_order || backwards || position_stream {
        // Within one segment the rows already carry their score in `keyed`;
        // this path is the one that did not sort, so it scores from scratch.
        let owned: Vec<String> = score_terms
            .iter()
            .map(|t| String::from_utf8_lossy(t.folded()).into_owned())
            .collect();
        let terms: Vec<&str> = owned.iter().map(String::as_str).collect();
        sort_hits(&mut hits, want.sort, want.descending, &terms);
    }
    let hits: Vec<Hit> = hits
        .into_iter()
        .skip(want.offset)
        .take(want.limit)
        .collect();

    Some(Found {
        hits,
        total,
        capped,
        early_exit: done,
        rows_visited: visited,
        rows_built,
        ..Found::default()
    })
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
