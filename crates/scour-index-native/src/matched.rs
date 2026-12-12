//! A segment's matching rows as one bit per row, built in parallel across
//! cache-line-disjoint slices with zero per-thread heap allocations.

use crate::columns::BLOCK;
use crate::search::{Plan, Segment, blocks_worth_opening, runs_of, search_threads};

/// Alignment of each worker's byte slice: 64 bytes = 512 rows = 16 blocks,
/// matching one CPU cache line and [`crate::rank::LiveRank`]'s stride.
const SLICE_BYTES: usize = 64;

/// Parallel threshold in candidate blocks (65,536 rows).
const PARALLEL_BLOCKS: usize = 2_048;

pub(crate) struct Matched {
    /// Non-empty whenever `seg.rows() > 0`, so [`crate::rank::LiveRank`] never
    /// mistakes an all-zero match bitmap for an unallocated all-live segment.
    pub bits: Vec<u8>,
    pub visited: u64,
}

impl Matched {
    pub(crate) fn build(
        seg: &Segment<'_>,
        plan: &Plan,
        blocks: &[u32],
        has_veto: bool,
        veto: &(dyn Fn(usize) -> bool + Sync),
    ) -> Matched {
        let rows = seg.rows();
        if rows == 0 {
            return Matched {
                bits: Vec::new(),
                visited: 0,
            };
        }
        let mut bits = vec![0u8; rows.div_ceil(8)];
        if blocks.is_empty() {
            return Matched { bits, visited: 0 };
        }
        let threads = search_threads();
        if blocks.len() < PARALLEL_BLOCKS || threads <= 1 {
            let visited = fill_slice(seg, plan, blocks, 0, &mut bits, has_veto, veto);
            return Matched { bits, visited };
        }
        let per = bits
            .len()
            .div_ceil(threads)
            .div_ceil(SLICE_BYTES)
            .max(1)
            * SLICE_BYTES;
        let visited = std::thread::scope(|scope| {
            let mut tasks = Vec::with_capacity(threads);
            for (k, slice) in bits.chunks_mut(per).enumerate() {
                let byte_offset = k * per;
                let block_lo = ((byte_offset * 8) / BLOCK) as u32;
                let block_hi = ((byte_offset + slice.len()) * 8).div_ceil(BLOCK) as u32;
                let start = blocks.partition_point(|&b| b < block_lo);
                let end = start + blocks[start..].partition_point(|&b| b < block_hi);
                let sub = &blocks[start..end];
                if sub.is_empty() {
                    continue;
                }
                tasks.push(scope.spawn(move || {
                    fill_slice(seg, plan, sub, byte_offset, slice, has_veto, veto)
                }));
            }
            tasks
                .into_iter()
                .map(|t| match t.join() {
                    Ok(v) => v,
                    Err(p) => std::panic::resume_unwind(p),
                })
                .sum()
        });
        Matched { bits, visited }
    }

    pub(crate) fn candidate_blocks(seg: &Segment<'_>, plan: &Plan) -> Vec<u32> {
        blocks_worth_opening(seg, plan)
    }
}

fn fill_slice(
    seg: &Segment<'_>,
    plan: &Plan,
    blocks: &[u32],
    byte_offset: usize,
    slice: &mut [u8],
    has_veto: bool,
    veto: &(dyn Fn(usize) -> bool + Sync),
) -> u64 {
    let mut visited = 0u64;
    let runs = runs_of(blocks, seg.rows());
    if !plan.needs_name() {
        for (from, to) in runs {
            visited += (to - from) as u64;
            for row in from..to {
                if seg.is_alive(row)
                    && plan.accepts(seg, row, b"")
                    && (!has_veto || !veto(row))
                {
                    slice[row / 8 - byte_offset] |= 1 << (row % 8);
                }
            }
        }
    } else {
        for (from, to) in runs {
            seg.folded.walk_range(from, to, |row, name| {
                visited += 1;
                if seg.is_alive(row)
                    && plan.accepts(seg, row, name)
                    && (!has_veto || !veto(row))
                {
                    slice[row / 8 - byte_offset] |= 1 << (row % 8);
                }
                true
            });
        }
    }
    visited
}
