//! Which rows of a block match, decided for the block at once.
//!
//! A bit a row: the live ones, narrowed by each clause in turn. A column is
//! decoded once for its thirty-two values and a term looked for once in the
//! block's names, where a row at a time each was found and parsed thirty-two
//! times over. [`Plan::accepts`] says the same of one row, for a row reached
//! out of order.

use super::cut::Cut;
use super::test::{depth_in, place_in};
use super::*;
use crate::columns::{BLOCK, Field};
use scour_core::{Cmp, Place};
use std::borrow::Cow;

/// A segment's rows seen through a plan, by one thread. Blocks are asked for in
/// any order; what was read for one is kept until the next.
pub(crate) struct Sieve<'a, 'p> {
    plan: Cow<'p, Plan>,
    rows: Rows<'a>,
}

/// The rows of one block, and what was read of them.
struct Rows<'a> {
    seg: Segment<'a>,
    cut: Cut<'a>,
    values: [i64; BLOCK],
}

impl<'a, 'p> Sieve<'a, 'p> {
    pub(crate) fn new(seg: &Segment<'a>, plan: &'p Plan) -> Sieve<'a, 'p> {
        Sieve {
            plan: plan.for_one_thread(),
            rows: Rows {
                seg: *seg,
                cut: Cut::new(seg.folded),
                values: [0; BLOCK],
            },
        }
    }

    /// The block's rows that are live and match, its first row lowest.
    #[inline]
    pub(crate) fn matching(&mut self, block: usize) -> u32 {
        let rows = &mut self.rows;
        rows.cut.turn_to(block);
        let mut left = rows.seg.alive_in(block);
        for clause in &self.plan.clauses {
            if left == 0 {
                break;
            }
            left = rows.passing(clause, block, left);
        }
        left
    }

    /// The folded name of a row of the block last asked about.
    #[inline]
    pub(crate) fn name(&mut self, i: usize) -> &'a [u8] {
        self.rows.cut.name(i)
    }
}

impl Rows<'_> {
    /// Those of `left` that any alternative of the clause takes.
    fn passing(&mut self, clause: &Clause, block: usize, left: u32) -> u32 {
        let mut taken = 0u32;
        for (negated, test) in &clause.alts {
            let open = left & !taken;
            if open == 0 {
                break;
            }
            let hits = self.hits(test, block, open);
            taken |= open & if *negated { !hits } else { hits };
        }
        taken
    }

    /// Which of the `open` rows pass; what is said of the others is not meant.
    fn hits(&mut self, test: &Test, block: usize, open: u32) -> u32 {
        match test {
            Test::Never => 0,
            Test::Num {
                field,
                cmp,
                value,
                span,
            } => self.compared(*field, *cmp, *value, *span, block),
            Test::DirIn(scope) => {
                self.values(Field::DirId, block, |dir| scope.contains(dir as u32))
            }
            Test::KindIn(mask) => self.values(Field::Kind, block, |kind| {
                (0..16).contains(&kind) && mask & 1 << kind != 0
            }),
            Test::Bits {
                field,
                mask,
                want,
                any,
            } => self.values(*field, block, |got| match got & mask {
                got if *any => got != 0,
                got => got == *want,
            }),
            Test::Depth { depths, cmp, value } => self.values(Field::DirId, block, |dir| {
                cmp.holds(depth_in(depths, dir), *value)
            }),
            Test::NameHas(term) => self.cut.holding(term),
            Test::NameEndsWith(end) => self.cut.holding(end.closed()),
            Test::NameHasMarked(term) => {
                let (_, longer) = self.seg.names.respelled(block);
                self.spelled(test, term, longer, block, open)
            }
            Test::NameHasCased(term) => {
                let (other, _) = self.seg.names.respelled(block);
                self.spelled(test, term, other, block, open)
            }
            Test::PathIn(set) => self.in_paths(test, set, block, open),
            _ => {
                let could = self.could(test, block, open);
                self.each(test, block, open & could)
            }
        }
    }

    /// The rows worth asking what only a row by itself can answer.
    fn could(&mut self, test: &Test, block: usize, open: u32) -> u32 {
        match test {
            Test::Ext { ends, .. } if !ends.is_empty() => ends
                .iter()
                .fold(0, |held, end| held | self.cut.holding(end.closed())),
            Test::NameNear { halves, .. } if !halves.is_empty() => halves
                .iter()
                .fold(0, |held, half| held | self.cut.holding(half)),
            Test::NameGlob(wild) | Test::NameGlobMarked { folded: wild, .. } => {
                let mut could = open;
                for piece in &wild.pieces {
                    if could != 0 {
                        could &= self.cut.holding(piece);
                    }
                }
                could
            }
            Test::Own(places) => self.values(Field::DirId, block, |dir| {
                place_in(places, dir) != Place::Away
            }),
            _ => open,
        }
    }

    /// The rows whose fold holds a term and whose spelling does: the fold itself,
    /// but for the rows of `other`, which are asked one by one.
    fn spelled(&mut self, test: &Test, term: &Spelled, other: u32, block: usize, open: u32) -> u32 {
        let could = open & self.cut.holding(&term.folded);
        let mut hits = could & !other;
        if hits != 0 {
            hits &= self.cut.holding(&term.want);
        }
        hits | self.each(test, block, could & other)
    }

    /// A path holds a term in its folder, in its name, or across the slash
    /// between; only the last is asked of a row at a time.
    fn in_paths(&mut self, test: &Test, set: &PathSet, block: usize, open: u32) -> u32 {
        let known = |of: &[bool], dir: i64| of.get(dir as usize).copied().unwrap_or(false);
        let mut hits = self.values(Field::DirId, block, |dir| known(&set.whole, dir));
        let ending = self.those(|dir| known(&set.ending, dir));
        if let Some(term) = &set.in_name {
            // A name is asked with its marks where the path is.
            if set.marked {
                return hits | self.each(test, block, open & !hits);
            }
            hits |= self.cut.holding(term);
        }
        hits | self.each(test, block, open & !hits & ending)
    }

    /// A row at a time, for what only a whole name or a table can answer.
    fn each(&mut self, test: &Test, block: usize, open: u32) -> u32 {
        let (mut left, mut hits) = (open, 0u32);
        while left != 0 {
            let i = left.trailing_zeros() as usize;
            left &= left - 1;
            let name = self.cut.name(i);
            hits |= u32::from(evaluate(test, &self.seg, block * BLOCK + i, name)) << i;
        }
        hits
    }

    /// The rows whose value passes.
    fn values(&mut self, field: Field, block: usize, passes: impl Fn(i64) -> bool) -> u32 {
        self.seg.cols.decode(field, block, &mut self.values);
        self.those(passes)
    }

    /// The same of the values last decoded.
    fn those(&self, passes: impl Fn(i64) -> bool) -> u32 {
        let mut hits = 0u32;
        for (i, &value) in self.values.iter().enumerate() {
            hits |= u32::from(passes(value)) << i;
        }
        hits
    }

    /// The rows a comparison holds for. What it accepts is one stretch of
    /// numbers, so a block whose two ends are in it is taken undecoded.
    fn compared(&mut self, field: Field, cmp: Cmp, value: i64, span: i64, block: usize) -> u32 {
        let end = value.saturating_add(span);
        let passes = |got: i64| match cmp {
            Cmp::Eq if span > 1 => got >= value && got < end,
            cmp => cmp.holds(got, value),
        };
        match self.seg.cols.block_range(field, block) {
            Some((lo, hi)) if passes(lo) && passes(hi) => u32::MAX,
            _ => self.values(field, block, passes),
        }
    }
}
