//! Counting one segment's matches, a block at a time on several threads.
//!
//! A row at a time each question read its column and filed one more; an
//! extension was a name read and a string hashed. A block mostly lies in one
//! age band and often holds one kind, so its matches are added as a number,
//! and the extensions are read off the segment's extension order.

use super::*;
use crate::columns::BLOCK;
use crate::matched::without;
use crate::parts::{Stretches, shared};
use crate::search::{Cut, Segment, Sieve, blocks_worth_opening, folded_extension};
use scour_core::FacetBy;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

/// One question's counts: a kind and a band by number, anything else by its
/// text. A string each to look them up was 14 million allocations.
#[derive(Debug)]
pub(super) enum Count {
    Kinds(Box<[u64; 256]>),
    Bands(Vec<u64>),
    Keyed(HashMap<String, u64>),
}

impl Count {
    pub(super) fn of(by: &FacetBy) -> Count {
        match by {
            FacetBy::Kind => Count::Kinds(Box::new([0; 256])),
            FacetBy::Age { edges } => Count::Bands(vec![0; edges.len() + 1]),
            FacetBy::Size { edges } => Count::Bands(vec![0; edges.len() + 1]),
            FacetBy::Ext { .. } | FacetBy::Dir { .. } => Count::Keyed(HashMap::new()),
        }
    }

    pub(super) fn add(&mut self, other: Count) {
        match (self, other) {
            (Count::Kinds(to), Count::Kinds(from)) => {
                to.iter_mut().zip(from.iter()).for_each(|(t, f)| *t += f);
            }
            (Count::Bands(to), Count::Bands(from)) => {
                to.iter_mut().zip(from).for_each(|(t, f)| *t += f);
            }
            (Count::Keyed(to), Count::Keyed(from)) => {
                for (key, n) in from {
                    *to.entry(key).or_default() += n;
                }
            }
            _ => {}
        }
    }
}

/// Every question's counts over one segment.
pub(super) struct Tally {
    pub(super) counts: Vec<Count>,
    pub(super) seen: usize,
}

/// What is asked, the same of every segment.
pub(super) struct Asked<'r> {
    pub(super) by: &'r [FacetBy],
    pub(super) now: i64,
    /// Rows still to be counted, `usize::MAX` for all there are.
    pub(super) room: usize,
}

/// Count a segment's matches. All of them are counted on several threads; up
/// to so many, in row order on one, which decides the same rows every time.
pub(super) fn count(
    seg: &Segment<'_>,
    plan: &Plan,
    doomed: &Doomed<'_>,
    asked: &Asked<'_>,
) -> Tally {
    let blocks = blocks_worth_opening(seg, plan);
    let wants_ext = asked.by.iter().any(|b| matches!(b, FacetBy::Ext { .. }));
    // The matching files, a mask a block: their extensions are counted after,
    // the way that suits how many there are.
    let files: Vec<AtomicU32> = match wants_ext {
        true => (0..seg.rows().div_ceil(BLOCK))
            .map(|_| AtomicU32::new(0))
            .collect(),
        false => Vec::new(),
    };
    let work = |stretches: &Stretches| {
        let mut sieve = Sieve::new(seg, plan);
        let mut part = Part::new(seg, asked);
        while part.room > 0
            && let Some(stretch) = stretches.next()
        {
            for &block in &blocks[stretch] {
                let block = block as usize;
                let mut found = sieve.matching(block);
                if !doomed.is_empty() {
                    let row = |i| block * BLOCK + i;
                    found = without(found, |i| doomed.takes(seg, row(i), seg.dir_id(row(i))));
                }
                let found = part.add(block, found);
                if let Some(files) = files.get(block) {
                    files.store(found & !seg.dirs_in(block), Ordering::Relaxed);
                }
            }
        }
        (part.counts, asked.room - part.room)
    };
    let parts = match asked.room {
        usize::MAX => shared(blocks.len(), work),
        _ => vec![work(&Stretches::of(blocks.len(), false))],
    };
    let mut all = Tally {
        counts: asked.by.iter().map(Count::of).collect(),
        seen: 0,
    };
    for (counts, seen) in parts {
        all.seen += seen;
        for (to, from) in all.counts.iter_mut().zip(counts) {
            to.add(from);
        }
    }
    if wants_ext {
        let found = extensions(seg, &files);
        for (by, count) in asked.by.iter().zip(&mut all.counts) {
            if let (FacetBy::Ext { .. }, Count::Keyed(n)) = (by, count) {
                for (ext, files) in &found {
                    *n.entry(ext.clone()).or_default() += files;
                }
            }
        }
    }
    all
}

/// What one thread has counted.
struct Part<'a, 'r> {
    seg: Segment<'a>,
    asked: &'r Asked<'r>,
    counts: Vec<Count>,
    room: usize,
    values: [i64; BLOCK],
    names: Spelled,
}

impl<'a, 'r> Part<'a, 'r> {
    fn new(seg: &Segment<'a>, asked: &'r Asked<'r>) -> Part<'a, 'r> {
        Part {
            seg: *seg,
            asked,
            counts: asked.by.iter().map(Count::of).collect(),
            room: asked.room,
            values: [0; BLOCK],
            names: Spelled::default(),
        }
    }

    /// Count these rows of a block, the first there is room for, and say which.
    fn add(&mut self, block: usize, mut found: u32) -> u32 {
        while found.count_ones() as usize > self.room {
            found &= !(1 << found.ilog2());
        }
        if found == 0 {
            return 0;
        }
        self.room -= found.count_ones() as usize;
        let mut counts = std::mem::take(&mut self.counts);
        for (by, count) in self.asked.by.iter().zip(&mut counts) {
            match (by, count) {
                (FacetBy::Kind, Count::Kinds(n)) => {
                    self.by_value(
                        Field::Kind,
                        block,
                        found,
                        |kind| kind as u8 as usize,
                        &mut n[..],
                    );
                }
                (FacetBy::Age { edges }, Count::Bands(n)) => {
                    // Ascending, so the first band it fits is its own; and a row
                    // between two of one band is of that band.
                    let now = self.asked.now;
                    let band = |mtime: i64| {
                        let days = (now - mtime).max(0) / 86_400;
                        let fits = edges.iter().position(|&e| days <= i64::from(e));
                        fits.unwrap_or(edges.len())
                    };
                    self.by_value(Field::Mtime, block, found, band, n);
                }
                (FacetBy::Size { edges }, Count::Bands(n)) => {
                    // Unknown (-1) is below every edge, as `size:<…` reads it.
                    let band = |size: i64| edges.partition_point(|&e| e < size.max(0) as u64);
                    self.by_value(Field::Size, block, found, band, n);
                }
                (FacetBy::Dir { path, .. }, Count::Keyed(n)) => {
                    self.by_child(path, block, found, n)
                }
                _ => {}
            }
        }
        self.counts = counts;
        found
    }

    /// Add rows to the slot their value has. `slot` never turns back as values
    /// grow, so a block whose ends share a slot is counted without its values;
    /// a kind's is itself, where only a block of one kind has equal ends.
    fn by_value(
        &mut self,
        field: Field,
        block: usize,
        mut found: u32,
        slot: impl Fn(i64) -> usize,
        n: &mut [u64],
    ) {
        if let Some((lo, hi)) = self.seg.cols.block_range(field, block)
            && slot(lo) == slot(hi)
        {
            n[slot(lo)] += u64::from(found.count_ones());
            return;
        }
        self.seg.cols.decode(field, block, &mut self.values);
        while found != 0 {
            n[slot(self.values[found.trailing_zeros() as usize])] += 1;
            found &= found - 1;
        }
    }

    /// Add rows to the child of `parent` each lies in or is.
    fn by_child(
        &mut self,
        parent: &str,
        block: usize,
        mut found: u32,
        n: &mut HashMap<String, u64>,
    ) {
        while found != 0 {
            let row = block * BLOCK + found.trailing_zeros() as usize;
            found &= found - 1;
            let name = self.names.of(&self.seg, row).unwrap_or_default();
            let path = self.seg.path(row, name);
            if let Some(rest) = path
                .strip_prefix(parent.trim_end_matches('/'))
                .and_then(|rest| rest.strip_prefix('/'))
            {
                let child = rest.split('/').next().unwrap_or(rest);
                *n.entry(child.to_owned()).or_default() += 1;
            }
        }
    }
}

/// A position of the extension order costs about a sixteenth of a name read
/// and its extension looked up.
const ORDER_SHARE: usize = 16;

/// How many of `files` are under each extension; an extension may come more
/// than once.
fn extensions(seg: &Segment<'_>, files: &[AtomicU32]) -> Vec<(String, u64)> {
    let of = |block: usize| files[block].load(Ordering::Relaxed);
    let matched: usize = (0..files.len()).map(|b| of(b).count_ones() as usize).sum();
    if matched == 0 {
        return Vec::new();
    }
    let order = seg
        .eorder
        .filter(|order| order.rows() == seg.rows() && matched * ORDER_SHARE >= seg.rows());
    let name = |ext: &[u8]| String::from_utf8_lossy(ext).into_owned();
    let Some(order) = order else {
        let parts = shared(files.len(), |stretches| {
            let mut cut = Cut::new(seg.folded);
            let mut counts: HashMap<&[u8], u64> = HashMap::new();
            while let Some(stretch) = stretches.next() {
                for block in stretch {
                    let mut left = of(block);
                    cut.turn_to(block);
                    while left != 0 {
                        let i = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let ext = folded_extension(seg, block * BLOCK + i, cut.name(i));
                        *counts.entry(ext).or_default() += 1;
                    }
                }
            }
            counts
        });
        let counts = parts.into_iter().flatten();
        return counts
            .filter(|(ext, _)| !ext.is_empty())
            .map(|(ext, n)| (name(ext), n))
            .collect();
    };
    // The rows of an extension are one group there: a group is counted on the
    // matching bits and named by the folded name of its first matching row —
    // folding is by character and the dot is its own, so the extension of the
    // fold is the fold of the extension.
    let takes = |row: u32| of(row as usize / BLOCK) >> (row as usize % BLOCK) & 1 != 0;
    let parts = shared(order.chunks(), |stretches| {
        let mut found: Vec<(String, u64)> = Vec::new();
        while let Some(chunks) = stretches.next() {
            order.groups_in(chunks, takes, |first, n| {
                let folded = seg.folded.get(first as usize).unwrap_or_default();
                let ext = folded_extension(seg, first as usize, folded.as_bytes());
                if !ext.is_empty() {
                    found.push((name(ext), n));
                }
            });
        }
        found
    });
    parts.concat()
}
