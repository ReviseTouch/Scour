//! A deep page in a numeric order, gathered from histogram bins in parallel
//! with column zone-map skipping instead of holding every row above the page.

use crate::columns::{BLOCK, Field};
use crate::search::{Plan, Segment, blocks_worth_opening, runs_of, search_threads, zone_key};

/// Mantissa bits a numeric bin keeps: exact below 4,096 and 1/4,096th above.
const MANTISSA: u32 = 12;
/// Bins on each side of zero; `mag` tops out at `(52 << 12) | 4095`.
const HALF: u32 = 1 << 18;
/// Parallel threshold per segment in candidate blocks (65,536 rows).
const PARALLEL_BLOCKS: usize = 2_048;

fn gather_rows() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("SCOUR_GATHER_ROWS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(400_000)
    })
}

#[inline]
fn mag(x: u64) -> u32 {
    if x < 1 << MANTISSA {
        return x as u32;
    }
    let e = 63 - x.leading_zeros();
    ((e - MANTISSA + 1) << MANTISSA) | ((x >> (e - MANTISSA)) as u32 & ((1 << MANTISSA) - 1))
}

#[inline]
pub(crate) fn bin(z: i64) -> u32 {
    if z >= 0 {
        HALF + mag(z as u64)
    } else {
        HALF - 1 - mag(!z as u64)
    }
}

fn bins_for(hist: &[u32], first: usize, last: usize) -> (u32, u32, usize, usize) {
    let (mut b1, mut b2, mut ahead, mut through) = (0, 0, 0, 0);
    let mut cum = 0usize;
    let mut found_first = false;
    for (b, &n) in hist.iter().enumerate() {
        if n == 0 {
            continue;
        }
        let next = cum + n as usize;
        if !found_first && first < next {
            b1 = b as u32;
            ahead = cum;
            found_first = true;
        }
        if last < next {
            b2 = b as u32;
            through = next;
            break;
        }
        cum = next;
    }
    (b1, b2, ahead, through - ahead)
}

pub(crate) struct Numeric {
    /// `(segment, row, value, mtime)`, unordered.
    pub rows: Vec<(u32, u32, i64, i64)>,
    /// How many of those precede the page once ordered.
    pub skip: usize,
    /// Total matching rows across all segments.
    pub total: usize,
    /// Rows inspected during the histogram pass.
    pub visited: u64,
}

pub(crate) struct NumericSeg<'a, 'h> {
    pub seg: &'a Segment<'a>,
    pub plan: &'h Plan,
    pub folders: &'h [(u32, i64)],
    pub has_veto: bool,
    pub veto: &'h (dyn Fn(usize) -> bool + Sync),
}

#[inline]
fn row_val(
    seg: &Segment<'_>,
    field: Field,
    row: usize,
    folders: &[(u32, i64)],
    folder_at: &mut usize,
) -> i64 {
    if !folders.is_empty() {
        while *folder_at < folders.len() && (folders[*folder_at].0 as usize) < row {
            *folder_at += 1;
        }
        if *folder_at < folders.len()
            && folders[*folder_at].0 as usize == row
            && seg.num(Field::IsDir, row) != 0
        {
            return folders[*folder_at].1;
        }
    }
    seg.num(field, row)
}

#[inline]
fn block_key_bins(
    seg: &Segment<'_>,
    field: Field,
    descending: bool,
    block: u32,
    folders: &[(u32, i64)],
    f_blk: &mut usize,
) -> (i64, i64, u32, u32) {
    let (mut lo, mut hi) = seg
        .cols
        .block_range(field, block as usize)
        .filter(|&(l, h)| l <= h)
        .unwrap_or((i64::MIN, i64::MAX));
    if !folders.is_empty() {
        let from = block as usize * BLOCK;
        let to = from + BLOCK;
        while *f_blk < folders.len() && (folders[*f_blk].0 as usize) < from {
            *f_blk += 1;
        }
        let mut j = *f_blk;
        while j < folders.len() && (folders[j].0 as usize) < to {
            lo = lo.min(folders[j].1);
            hi = hi.max(folders[j].1);
            j += 1;
        }
    }
    let (k_min, k_max) = if descending { (!hi, !lo) } else { (lo, hi) };
    (k_min, k_max, bin(k_min), bin(k_max))
}

fn scan_chunk(
    s: &NumericSeg<'_, '_>,
    sub: &[u32],
    field: Field,
    mut on_match: impl FnMut(usize, i64),
) -> u64 {
    if sub.is_empty() {
        return 0;
    }
    let first_row = sub[0] as usize * BLOCK;
    let mut folder_at = s
        .folders
        .partition_point(|&(r, _)| (r as usize) < first_row);
    let mut visited = 0u64;
    let runs = runs_of(sub, s.seg.rows());
    if !s.plan.needs_name() {
        for (from, to) in runs {
            visited += (to - from) as u64;
            for row in from..to {
                if s.seg.is_alive(row)
                    && s.plan.accepts(s.seg, row, b"")
                    && (!s.has_veto || !(s.veto)(row))
                {
                    on_match(row, row_val(s.seg, field, row, s.folders, &mut folder_at));
                }
            }
        }
    } else {
        for (from, to) in runs {
            s.seg.folded.walk_range(from, to, |row, name| {
                visited += 1;
                if s.seg.is_alive(row)
                    && s.plan.accepts(s.seg, row, name)
                    && (!s.has_veto || !(s.veto)(row))
                {
                    on_match(row, row_val(s.seg, field, row, s.folders, &mut folder_at));
                }
                true
            });
        }
    }
    visited
}

/// Run `step` over `blks`, splitting across `threads` when large enough.
fn fold_blocks<T: Send>(
    s: &NumericSeg<'_, '_>,
    blks: &[u32],
    field: Field,
    threads: usize,
    init: impl Fn() -> T + Sync,
    step: impl Fn(&mut T, usize, i64) + Sync,
) -> (Vec<T>, u64) {
    if blks.len() < PARALLEL_BLOCKS || threads <= 1 {
        let mut state = init();
        let vis = scan_chunk(s, blks, field, |row, v| step(&mut state, row, v));
        return (vec![state], vis);
    }
    let per = blks.len().div_ceil(threads).max(1);
    let parts: Vec<(T, u64)> = std::thread::scope(|scope| {
        let tasks: Vec<_> = blks
            .chunks(per)
            .map(|sub| {
                scope.spawn(|| {
                    let mut state = init();
                    let vis = scan_chunk(s, sub, field, |row, v| step(&mut state, row, v));
                    (state, vis)
                })
            })
            .collect();
        tasks
            .into_iter()
            .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    let mut states = Vec::with_capacity(parts.len());
    let mut visited = 0u64;
    for (st, vis) in parts {
        states.push(st);
        visited += vis;
    }
    (states, visited)
}

/// Parallel two-pass (or three-pass on massive single-value ties) selection.
pub(crate) fn reach_segments(
    segs: &[NumericSeg<'_, '_>],
    field: Field,
    descending: bool,
    offset: usize,
    limit: usize,
) -> Option<Numeric> {
    let blocks: Vec<Vec<u32>> = segs
        .iter()
        .map(|s| blocks_worth_opening(s.seg, s.plan))
        .collect();
    let threads = search_threads();
    let (mut hist, total, visited) = pass_hist(segs, &blocks, field, descending, threads);
    if offset >= total || limit == 0 {
        return Some(Numeric {
            rows: Vec::new(),
            skip: 0,
            total,
            visited,
        });
    }
    let last = (offset + limit).min(total) - 1;
    let (b1, b2, mut ahead, mut inside) = bins_for(&hist, offset, last);

    let mut only: Option<(i64, u32, u32)> = None;
    if inside > gather_rows() {
        if b1 != b2 {
            return None;
        }
        hist.fill(0);
        let (lo, hi) = pass_tie_hist(segs, &blocks, field, descending, b1, &mut hist, threads);
        if lo != hi {
            return None;
        }
        let (m1, m2, before, within) = bins_for(&hist, offset - ahead, last - ahead);
        if within > gather_rows() {
            return None;
        }
        ahead += before;
        inside = within;
        only = Some((lo, m1, m2));
    }
    drop(hist);

    let mut rows = pass_gather(segs, &blocks, field, descending, (b1, b2), only, inside, threads);
    if rows.len() != inside {
        return None;
    }
    let (first, last) = (offset - ahead, last - ahead);
    let key = |r: &(i64, i64, u32, u32)| (r.0, r.1);
    rows.select_nth_unstable_by_key(first, key);
    let lo = key(&rows[first]);
    let hi = if last > first {
        let tail = &mut rows[first + 1..];
        tail.select_nth_unstable_by_key(last - first - 1, key);
        key(&tail[last - first - 1])
    } else {
        lo
    };
    let before = rows.iter().filter(|r| key(r) < lo).count();
    let unz = |k: i64| if descending { !k } else { k };
    let rows = rows
        .into_iter()
        .filter(|r| (lo..=hi).contains(&key(r)))
        .map(|(k, d, s, r)| (s, r, unz(k), !d))
        .collect();
    Some(Numeric {
        rows,
        skip: first - before,
        total,
        visited,
    })
}

fn pass_hist(
    segs: &[NumericSeg<'_, '_>],
    blocks: &[Vec<u32>],
    field: Field,
    descending: bool,
    threads: usize,
) -> (Vec<u32>, usize, u64) {
    let bins = 2 * HALF as usize;
    let mut hist = vec![0u32; bins];
    let mut total = 0usize;
    let mut visited = 0u64;
    for (s, blks) in segs.iter().zip(blocks) {
        let (parts, vis) = fold_blocks(
            s,
            blks,
            field,
            threads,
            || (vec![0u32; bins], 0usize),
            |(h, cnt), _, v| {
                h[bin(zone_key(v, descending)) as usize] += 1;
                *cnt += 1;
            },
        );
        visited += vis;
        for (h, cnt) in parts {
            total += cnt;
            for (dst, &src) in hist.iter_mut().zip(&h) {
                *dst += src;
            }
        }
    }
    (hist, total, visited)
}

fn pass_tie_hist(
    segs: &[NumericSeg<'_, '_>],
    blocks: &[Vec<u32>],
    field: Field,
    descending: bool,
    target_bin: u32,
    hist: &mut [u32],
    threads: usize,
) -> (i64, i64) {
    let bins = hist.len();
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for (s, blks) in segs.iter().zip(blocks) {
        let mut f_blk = 0usize;
        let narrowed: Vec<u32> = blks
            .iter()
            .copied()
            .filter(|&b| {
                let (_, _, b_lo, b_hi) =
                    block_key_bins(s.seg, field, descending, b, s.folders, &mut f_blk);
                b_lo <= target_bin && target_bin <= b_hi
            })
            .collect();
        let (parts, _) = fold_blocks(
            s,
            &narrowed,
            field,
            threads,
            || (vec![0u32; bins], i64::MAX, i64::MIN),
            |(h, l, r), row, v| {
                let k = zone_key(v, descending);
                if bin(k) == target_bin {
                    *l = (*l).min(k);
                    *r = (*r).max(k);
                    let m = s.seg.num_of(Field::Mtime, row);
                    h[bin(zone_key(m, true)) as usize] += 1;
                }
            },
        );
        for (h, l, r) in parts {
            lo = lo.min(l);
            hi = hi.max(r);
            for (dst, &src) in hist.iter_mut().zip(&h) {
                *dst += src;
            }
        }
    }
    (lo, hi)
}

#[allow(clippy::too_many_arguments)]
fn pass_gather(
    segs: &[NumericSeg<'_, '_>],
    blocks: &[Vec<u32>],
    field: Field,
    descending: bool,
    (b1, b2): (u32, u32),
    only: Option<(i64, u32, u32)>,
    inside: usize,
    threads: usize,
) -> Vec<(i64, i64, u32, u32)> {
    let mut rows = Vec::with_capacity(inside);
    for (which, (s, blks)) in segs.iter().zip(blocks).enumerate() {
        let seg_id = which as u32;
        let mut f_blk = 0usize;
        let narrowed: Vec<u32> = blks
            .iter()
            .copied()
            .filter(|&b| {
                let (k_min, k_max, b_lo, b_hi) =
                    block_key_bins(s.seg, field, descending, b, s.folders, &mut f_blk);
                match only {
                    None => b_hi >= b1 && b_lo <= b2,
                    Some((val, m1, m2)) => {
                        val >= k_min
                            && val <= k_max
                            && s.seg
                                .cols
                                .block_range(Field::Mtime, b as usize)
                                .filter(|&(l, h)| l <= h)
                                .is_none_or(|(mlo, mhi)| bin(!mlo) >= m1 && bin(!mhi) <= m2)
                    }
                }
            })
            .collect();
        let (parts, _) = fold_blocks(s, &narrowed, field, threads, Vec::new, |out, row, v| {
            let k = zone_key(v, descending);
            match only {
                None if (b1..=b2).contains(&bin(k)) => {
                    out.push((k, zone_key(s.seg.num_of(Field::Mtime, row), true), seg_id, row as u32));
                }
                Some((val, m1, m2)) if k == val => {
                    let d = zone_key(s.seg.num_of(Field::Mtime, row), true);
                    if (m1..=m2).contains(&bin(d)) {
                        out.push((k, d, seg_id, row as u32));
                    }
                }
                _ => {}
            }
        });
        for part in parts {
            rows.extend(part);
        }
    }
    rows
}
