//! A page of a text order read off the front of the order the segment keeps.
//!
//! Where matches are common that is two hundred rows out of millions. Where they
//! are rare it reads on and on, each row somewhere else in the segment, while a
//! walk takes them as they lie, on every thread: so it is tried for a while.

use super::*;
use crate::columns::BLOCK;
use crate::extension_order::{Chunk, ExtensionOrder};
use crate::name_order::NameOrder;
use crate::order::PathOrder;
use scour_core::SortKey;

/// The most of a segment's rows to look at before walking it, as a share: a row
/// out of order costs what ten or so do in a walk, and the walk has threads.
const SHARE: usize = 128;

/// Rows to look at for each one the page needs, where a name is read of every
/// one, from its block's start: enough where one name in sixteen matches.
const NAMES_A_ROW: usize = 16;

/// The share of a segment that has to be more than those.
const NAMES_SHARE: usize = 32;

/// How many rows of an order are worth looking at for a page of `need`, with this
/// many blocks to open in all: none, where the page cannot be among so few.
pub(super) fn tries(seg: &Segment<'_>, plan: &Plan, need: usize, blocks: usize) -> usize {
    let names = need.saturating_mul(NAMES_A_ROW);
    let tries = match plan.needs_name() {
        true if names > seg.rows() / NAMES_SHARE => 0,
        true => names,
        false => seg.rows() / SHARE,
    };
    // At best every row of those blocks matches.
    let least = need.saturating_mul(seg.rows().div_ceil(BLOCK)) / blocks.max(1);
    if least > tries { 0 } else { tries }
}

/// A text order of a segment.
pub(super) enum Order<'a> {
    Name(NameOrder<'a>),
    /// Read a chunk at a time, and the chunk is kept.
    Ext(ExtensionOrder<'a>, Chunk),
    Path(PathOrder<'a>),
}

impl<'a> Order<'a> {
    /// The order a sort asks for, if the segment keeps it of all its rows.
    pub(super) fn of(seg: &Segment<'a>, sort: SortKey) -> Option<Order<'a>> {
        let order = match sort {
            SortKey::Name => Order::Name(seg.norder?),
            SortKey::Ext => Order::Ext(seg.eorder?, Chunk::default()),
            SortKey::Path => Order::Path(seg.porder?),
            _ => return None,
        };
        (order.rows() == seg.rows()).then_some(order)
    }

    fn rows(&self) -> usize {
        match self {
            Order::Name(order) => order.rows(),
            Order::Ext(order, _) => order.rows(),
            Order::Path(order) => order.rows(),
        }
    }

    fn at(&mut self, i: usize) -> Option<u32> {
        match self {
            Order::Name(order) => order.at(i),
            Order::Ext(order, chunk) => chunk.at(order, i),
            Order::Path(order) => order.at(i),
        }
    }

    /// Where the rows equal to the one at `i` begin; every path is one of its own.
    fn group(&self, i: usize) -> Option<usize> {
        match self {
            Order::Name(order) => order.group_at_or_before(i),
            Order::Ext(order, _) => order.group_at_or_before(i),
            Order::Path(_) => Some(i),
        }
    }

    /// The first rows that match, as many as the page needs, or `None` if the
    /// first `tries` rows do not hold them.
    pub(super) fn front(
        self,
        seg: &Segment<'_>,
        plan: &Plan,
        conceals: Option<&Veto<'_>>,
        want: Wanted,
        tries: usize,
    ) -> Option<Front> {
        let (need, named) = (want.offset + want.limit, plan.needs_name());
        let mut front = Front {
            rows: Vec::new(),
            visited: 0,
            ended: true,
        };
        for row in Rows::of(self, want.descending) {
            if front.visited == tries as u64 {
                return None;
            }
            front.visited += 1;
            // A number no row has is damage, already refused.
            let Some(row) = row.filter(|&row| seg.is_alive(row as usize)) else {
                continue;
            };
            let at = row as usize;
            let name = named.then(|| seg.folded.get(at)).flatten();
            let shown = plan.accepts(seg, at, name.unwrap_or_default().as_bytes())
                && !conceals.is_some_and(|hides| hides(seg, at));
            if shown {
                front.rows.push(row);
                front.ended = front.rows.len() < need;
            }
            if !front.ended {
                break;
            }
        }
        Some(front)
    }
}

/// What the front of an order gave.
pub(super) struct Front {
    pub(super) rows: Vec<u32>,
    pub(super) visited: u64,
    /// The order was read to its end: these are all that match.
    pub(super) ended: bool,
}

/// An order's rows from either end. From the last, those that are equal still
/// come as they do from the first: newest first, then by path.
struct Rows<'a> {
    order: Order<'a>,
    descending: bool,
    /// The place to read, the end of what is being gone through, its beginning.
    at: usize,
    end: usize,
    start: usize,
}

impl<'a> Rows<'a> {
    fn of(order: Order<'a>, descending: bool) -> Rows<'a> {
        let end = order.rows();
        let start = if descending { end } else { 0 };
        Rows {
            order,
            descending,
            at: start,
            end,
            start,
        }
    }
}

impl Iterator for Rows<'_> {
    /// `None` for a place that names no row of the segment.
    type Item = Option<u32>;

    fn next(&mut self) -> Option<Option<u32>> {
        if self.at == self.end {
            if !self.descending || self.start == 0 {
                return None;
            }
            self.end = self.start;
            self.start = self.order.group(self.end - 1)?;
            self.at = self.start;
        }
        self.at += 1;
        Some(self.order.at(self.at - 1))
    }
}
