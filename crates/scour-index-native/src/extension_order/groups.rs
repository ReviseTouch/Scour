//! The groups of the order: where each starts, and how many of its rows are
//! among some.

use std::sync::atomic::{AtomicU32, Ordering};

use super::{CHUNK, Chunk, ExtensionOrder};

impl ExtensionOrder<'_> {
    /// The groups met in these chunks and how many of their rows are in `taken`,
    /// a bit a row: each by the position of the first of them. One with none is
    /// left out, and one that runs on past either end is given by its part here.
    pub(crate) fn groups_in(
        &self,
        chunks: std::ops::Range<usize>,
        taken: &[AtomicU32],
        mut each: impl FnMut(u32, u64),
    ) {
        let mut rows = [0u32; CHUNK];
        let (mut first, mut count) = (0u32, 0u64);
        for chunk in chunks {
            let mut found = self.taken_in(chunk, &mut rows, taken);
            let mut add = |found: u32, count: &mut u64| {
                if *count == 0 && found != 0 {
                    first = (chunk * CHUNK) as u32 + found.trailing_zeros();
                }
                *count += u64::from(found.count_ones());
                first
            };
            let mut starts = crate::matched::rows_in(self.groups, chunk);
            while starts != 0 {
                // The rows before a start are the last of the group before it.
                let before = (starts & starts.wrapping_neg()) - 1;
                starts &= starts - 1;
                let first = add(found & before, &mut count);
                found &= !before;
                if count > 0 {
                    each(first, std::mem::take(&mut count));
                }
            }
            add(found, &mut count);
        }
        if count > 0 {
            each(first, count);
        }
    }

    /// Which positions of a chunk hold a row in `taken`; none of one that
    /// cannot be read.
    fn taken_in(&self, chunk: usize, rows: &mut [u32; CHUNK], taken: &[AtomicU32]) -> u32 {
        let word = |i: usize| taken.get(i).map_or(0, |bits| bits.load(Ordering::Relaxed));
        let n = CHUNK.min(self.rows.saturating_sub(chunk * CHUNK));
        let held = u32::MAX.checked_shr((CHUNK - n) as u32).unwrap_or(0);
        // Steps of one bit are ones: rows that follow each other, a third of all
        // chunks, are thirty-two bits read at once.
        if let Some([1, a, b, c, d, ..]) = self.body(chunk) {
            let row = u32::from_le_bytes([*a, *b, *c, *d]);
            let (at, shift) = (row as usize / CHUNK, row % CHUNK as u32);
            let bits = u64::from(word(at)) | u64::from(word(at + 1)) << CHUNK;
            return (bits >> shift) as u32 & held;
        }
        if self.decode(chunk, rows).is_none() {
            return 0;
        }
        let mut found = 0;
        for (i, &row) in rows.iter().enumerate() {
            found |= (word(row as usize / CHUNK) >> (row % CHUNK as u32) & 1) << i;
        }
        found & held
    }

    /// Where a group starts in these chunks, and the row there; none where the
    /// chunk's bytes do not hold it.
    pub(crate) fn starts_in(
        &self,
        chunks: std::ops::Range<usize>,
        mut each: impl FnMut(u32, Option<u32>),
    ) {
        let mut held = Chunk::default();
        for chunk in chunks {
            let mut starts = crate::matched::rows_in(self.groups, chunk);
            while starts != 0 {
                let at = chunk * CHUNK + starts.trailing_zeros() as usize;
                starts &= starts - 1;
                if at < self.rows {
                    each(at as u32, held.at(self, at));
                }
            }
        }
    }
}
