//! One block of folded names, cut where its NULs are.
//!
//! A name's end was found with a `memchr` a row and a term with a search a row:
//! nine nanoseconds of the inner loop before anything was compared. Here the
//! block's thirty-two names are one stretch of bytes. No name holds a NUL and no
//! term but at its end, so a match found in the stretch lies inside one name.

use super::Needle;
use super::bits::equal;
use crate::columns::BLOCK;
use crate::names::NameArena;

/// The most sixty-four bytes a block is masked by: thirty-two names of 255
/// bytes. A longer block has its names read one at a time.
const CHUNKS: usize = 128;

/// A row's bit, and none for a row no block has: a damaged arena may hold
/// more NULs than names.
#[inline(always)]
fn bit(row: u32) -> u32 {
    1u32.checked_shl(row).unwrap_or(0)
}

/// The names of the block last asked about.
pub(crate) struct Cut<'a> {
    names: NameArena<'a>,
    block: usize,
    /// The block's own bytes, and the arena from its first name on.
    len: usize,
    bytes: &'a [u8],
    /// Where the block's NULs are, once `masked`.
    nuls: [u64; CHUNKS],
    masked: bool,
    /// Where each name begins, and one past the last; `placed` are known.
    starts: [u32; BLOCK + 1],
    placed: usize,
}

impl<'a> Cut<'a> {
    pub(crate) fn new(names: NameArena<'a>) -> Cut<'a> {
        Cut {
            names,
            block: usize::MAX,
            len: 0,
            bytes: &[],
            nuls: [0; CHUNKS],
            masked: false,
            starts: [0; BLOCK + 1],
            placed: 0,
        }
    }

    /// Turn to a block. Nothing is read until something is asked of it.
    pub(crate) fn turn_to(&mut self, block: usize) {
        if self.block == block {
            return;
        }
        let all = self.names.bytes();
        let from = self.names.block_start(block).unwrap_or(all.len());
        let to = self.names.block_start(block + 1).unwrap_or(all.len());
        self.block = block;
        self.bytes = all.get(from..).unwrap_or_default();
        self.len = to.saturating_sub(from).min(self.bytes.len());
        self.masked = false;
        self.placed = 0;
    }

    /// Whether the block is too long to be masked.
    pub(super) fn is_long(&self) -> bool {
        self.len > CHUNKS * 64
    }

    /// The `at`-th sixty-four bytes from the block's first name; what is past
    /// the arena's end reads as zeroes, and past the block's is the next one's.
    #[inline(always)]
    fn chunk(&self, at: usize) -> [u8; 64] {
        let from = at * 64;
        if let Some(whole) = self.bytes.get(from..from + 64) {
            return whole.try_into().unwrap_or([0; 64]);
        }
        let mut padded = [0u8; 64];
        let rest = self.bytes.get(from..).unwrap_or_default();
        padded[..rest.len()].copy_from_slice(rest);
        padded
    }

    fn chunks(&self) -> usize {
        self.len.div_ceil(64)
    }

    fn mask(&mut self) {
        if self.masked {
            return;
        }
        let chunks = self.chunks();
        for at in 0..chunks {
            self.nuls[at] = equal(&self.chunk(at), 0);
        }
        // The NULs after the block's last are other names' ends.
        if let Some(last) = chunks.checked_sub(1)
            && !self.len.is_multiple_of(64)
        {
            self.nuls[last] &= (1 << (self.len % 64)) - 1;
        }
        self.masked = true;
    }

    /// Find where every name of the block begins.
    fn place(&mut self) {
        let mut n = 0;
        let mut end = |at: usize| {
            if n < BLOCK {
                n += 1;
                self.starts[n] = at as u32 + 1;
            }
        };
        if self.len > CHUNKS * 64 {
            memchr::memchr_iter(0, &self.bytes[..self.len]).for_each(&mut end);
        } else {
            for (at, &nuls) in self.nuls[..self.len.div_ceil(64)].iter().enumerate() {
                let mut left = nuls;
                while left != 0 {
                    end(at * 64 + left.trailing_zeros() as usize);
                    left &= left - 1;
                }
            }
        }
        self.placed = n;
    }

    /// The `i`-th name of the block; empty where the block holds no such row.
    #[inline]
    pub(crate) fn name(&mut self, i: usize) -> &'a [u8] {
        if self.placed == 0 {
            if !self.is_long() {
                self.mask();
            }
            self.place();
        }
        if i >= self.placed {
            return b"";
        }
        let (from, next) = (self.starts[i] as usize, self.starts[i + 1] as usize);
        self.bytes.get(from..next - 1).unwrap_or_default()
    }

    /// Which names hold the term, a bit each.
    pub(super) fn holding(&mut self, term: &Needle) -> u32 {
        if self.is_long() {
            // Each with its NUL, which an ending is looked for with.
            return (0..self.rows()).fold(0, |hits, i| {
                let name = self.starts[i] as usize..self.starts[i + 1] as usize;
                hits | u32::from(term.found_in(&self.bytes[name])) << i
            });
        }
        match *term.folded() {
            [] => u32::MAX,
            [only] => {
                self.mask();
                self.with_bytes(only, None)
            }
            [first, second] => {
                self.mask();
                self.with_bytes(first, Some(second))
            }
            _ => self.with_term(term),
        }
    }

    /// How many names the block holds.
    fn rows(&mut self) -> usize {
        self.name(0);
        self.placed
    }

    /// The names holding a byte, or one byte and then the other. Most names
    /// hold a common letter, so nothing here is done once a hit.
    fn with_bytes(&self, first: u8, second: Option<u8>) -> u32 {
        let (mut hits, mut row) = (0u32, 0u32);
        // Whether the name running on from the last chunk already holds it, and
        // whether that chunk ended on the first of two bytes.
        let (mut held, mut half) = (false, 0u64);
        for (at, &nuls) in self.nuls[..self.chunks()].iter().enumerate() {
            let bytes = self.chunk(at);
            let mut found = equal(&bytes, first);
            if let Some(second) = second {
                let next = found << 1 | half;
                half = found >> 63;
                found = equal(&bytes, second) & next;
            }
            // Added to a run of name bytes, a hit carries up to the run's NUL.
            let (sum, over) = (!nuls).overflowing_add(found);
            let (sum, more) = sum.overflowing_add(u64::from(held));
            held = over | more;
            let mut ends = sum & nuls;
            while ends != 0 {
                let end = ends & ends.wrapping_neg();
                hits |= bit(row + (nuls & (end - 1)).count_ones());
                ends ^= end;
            }
            row += nuls.count_ones();
        }
        hits
    }

    /// The names holding a term of three bytes or more, or a shorter one with
    /// its name's NUL: looked for in the whole block, which few of them are in.
    fn with_term(&mut self, term: &Needle) -> u32 {
        let block = &self.bytes[..self.len];
        let Some(mut hit) = term.place_in(block) else {
            return 0;
        };
        self.mask();
        let (mut hits, mut row, mut at) = (0u32, 0u32, 0usize);
        loop {
            while at < hit / 64 {
                row += self.nuls[at].count_ones();
                at += 1;
            }
            let before = (1u64 << (hit % 64)) - 1;
            hits |= bit(row + (self.nuls[at] & before).count_ones());
            // On from the end of that name: once in it is enough.
            let (mut chunk, mut left) = (at, self.nuls[at] & !before);
            while left == 0 {
                chunk += 1;
                match self.nuls[..self.len.div_ceil(64)].get(chunk) {
                    Some(&nuls) => left = nuls,
                    None => return hits,
                }
            }
            let next = chunk * 64 + left.trailing_zeros() as usize + 1;
            match term.place_in(&block[next..]) {
                Some(further) => hit = next + further,
                None => return hits,
            }
        }
    }
}
