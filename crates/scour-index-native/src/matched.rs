//! A segment's matching rows as one bit per row, built in parallel into the
//! one bitmap.

use crate::columns::BLOCK;
use crate::parts::{on_threads, search_threads, worth_sharing};
use crate::search::{Plan, Segment, Sieve, blocks_worth_opening};

/// The most of the bitmap a thread takes at a time, in blocks: 2 KB of it.
const SLICE_BLOCKS: usize = 512;

/// The rows of one block in a bitmap, its first row lowest.
#[inline]
pub(crate) fn rows_in(bits: &[u8], block: usize) -> u32 {
    let at = block * (BLOCK / 8);
    if let Some(whole) = bits.get(at..at + BLOCK / 8) {
        return u32::from_le_bytes([whole[0], whole[1], whole[2], whole[3]]);
    }
    let mut word = [0u8; BLOCK / 8];
    for (to, from) in word.iter_mut().zip(bits.get(at..).unwrap_or_default()) {
        *to = *from;
    }
    u32::from_le_bytes(word)
}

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
        let mut bits = vec![0u8; seg.rows().div_ceil(8)];
        let threads = if worth_sharing(blocks.len()) {
            search_threads()
        } else {
            1
        };
        let size = (seg.rows() / BLOCK / (threads * 8)).clamp(1, SLICE_BLOCKS);
        let slices = parking_lot::Mutex::new(bits.chunks_mut(size * BLOCK / 8).enumerate());
        let veto = has_veto.then_some(veto);
        let visited = on_threads(threads, || {
            let mut sieve = Sieve::new(seg, plan);
            let mut visited = 0;
            loop {
                let Some((k, slice)) = slices.lock().next() else {
                    return visited;
                };
                let first = (k * size) as u32;
                let from = blocks.partition_point(|&b| b < first);
                let to = blocks.partition_point(|&b| b < first + size as u32);
                visited += fill(&mut sieve, seg, &blocks[from..to], first, slice, veto);
            }
        });
        Matched {
            bits,
            visited: visited.into_iter().sum(),
        }
    }

    pub(crate) fn candidate_blocks(seg: &Segment<'_>, plan: &Plan) -> Vec<u32> {
        blocks_worth_opening(seg, plan)
    }
}

/// Mark these blocks' matches in `slice`, which begins at block `first`. Says
/// how many rows were tested.
fn fill(
    sieve: &mut Sieve<'_, '_>,
    seg: &Segment<'_>,
    blocks: &[u32],
    first: u32,
    slice: &mut [u8],
    veto: Option<&(dyn Fn(usize) -> bool + Sync)>,
) -> u64 {
    let mut visited = 0;
    for &block in blocks {
        let from = block as usize * BLOCK;
        visited += seg.rows().saturating_sub(from).min(BLOCK) as u64;
        let mut found = sieve.matching(block as usize);
        if let Some(veto) = veto {
            found = without(found, |i| veto(from + i));
        }
        let at = (block - first) as usize * (BLOCK / 8);
        for (to, byte) in slice[at..].iter_mut().zip(found.to_le_bytes()) {
            *to = byte;
        }
    }
    visited
}

/// The rows of a block's mask that `takes` leaves.
#[inline]
pub(crate) fn without(found: u32, mut takes: impl FnMut(usize) -> bool) -> u32 {
    let (mut left, mut kept) = (found, found);
    while left != 0 {
        let i = left.trailing_zeros();
        left &= left - 1;
        if takes(i as usize) {
            kept &= !(1 << i);
        }
    }
    kept
}
