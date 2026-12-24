//! One thread's walk over blocks, by the order asked for.

use super::*;
use crate::columns::{BLOCK, Field};
use scour_core::SortKey;

/// How a walk comes to its page.
#[derive(Clone, Copy)]
enum By {
    /// The order the rows are in: newest first. The first that match are it.
    Newest,
    /// The same read from its end.
    Oldest,
    /// A number, of which every block says its least and its most.
    Number(Field),
    /// Anything else there is to sort by: a key made of every match.
    Key,
}

/// One thread's walk over blocks, and the page it holds of the rows it met.
pub(super) struct Walk<'a, 'q> {
    pub(super) reading: Reading<'a, 'q>,
    plan: &'q Plan,
    want: Wanted,
    folders: &'q [(u32, i64)],
    by: By,
    /// What a name is scored by, for a page by relevance.
    terms: Vec<Needle>,
    pub(super) page: Page,
    /// The page of a stored order, whose first rows are not chosen but taken.
    kept: Vec<u32>,
    /// The date that page ends on, read from the oldest on.
    edge: Option<i64>,
    /// Nothing more reaches the page: what is still read is read for the count.
    settled: bool,
    /// How many matches the other threads had counted when last asked.
    pub(super) elsewhere: usize,
    /// Blocks were left unread, the page and the count both being known.
    stopped: bool,
    paths: Paths,
}

impl<'a, 'q> Walk<'a, 'q> {
    pub(super) fn new(
        seg: &Segment<'a>,
        plan: &'q Plan,
        want: Wanted,
        conceals: Option<&'q Veto<'q>>,
        folders: &'q [(u32, i64)],
    ) -> Walk<'a, 'q> {
        let terms = match want.sort {
            SortKey::Relevance => plan.score_terms(),
            _ => Vec::new(),
        };
        let by = match want.sort {
            SortKey::Modified if !want.descending => By::Oldest,
            // With nothing to score all are equal, and equals come as they are
            // stored whichever way is asked: it is what a window opens with.
            SortKey::Relevance if !terms.is_empty() => By::Key,
            SortKey::Modified | SortKey::Relevance => By::Newest,
            sort => sort_field(sort).map_or(By::Key, By::Number),
        };
        Walk {
            reading: Reading::new(seg, plan, conceals),
            plan,
            want,
            folders,
            by,
            terms,
            page: Page::of(want.offset + want.limit, want.descending),
            kept: Vec::new(),
            edge: None,
            settled: false,
            elsewhere: 0,
            stopped: false,
            paths: Paths::new(),
        }
    }

    /// Walk the first `alone` of these blocks, and count the others if the page is
    /// known by then: what is left is for threads, each with a page of its own.
    pub(super) fn begin<'b>(&mut self, blocks: &'b [u32], alone: usize) -> &'b [u32] {
        let (now, left) = match self.by {
            // Every match is a candidate: there is nothing to find out.
            By::Key if alone < blocks.len() => return blocks,
            By::Oldest => {
                let (left, now) = blocks.split_at(blocks.len() - alone);
                (now, left)
            }
            _ => blocks.split_at(alone),
        };
        self.on(now);
        if !self.settled || left.is_empty() {
            return left;
        }
        let Reading { seg, conceals, .. } = &self.reading;
        let short = self.want.count_cap.saturating_sub(self.reading.counted);
        let (more, read) = count_in(seg, self.plan, *conceals, left, 0, short);
        self.reading.counted += more;
        self.reading.visited += read;
        self.stopped = more >= short;
        &[]
    }

    /// Walk on over these blocks; whether there is reason to go further.
    pub(super) fn on(&mut self, blocks: &[u32]) -> bool {
        match self.by {
            By::Oldest => blocks.iter().rev().all(|&block| self.take(block)),
            By::Number(field) => {
                let left = self.best_first(field, blocks);
                // Only these blocks are settled: the next may hold better.
                self.settled = true;
                left.iter().all(|&block| self.take(block));
                self.settled = false;
                true
            }
            _ => blocks.iter().all(|&block| self.take(block)),
        }
    }

    /// Take the blocks that may still reach the page, the best first: the others.
    fn best_first(&mut self, field: Field, blocks: &[u32]) -> Vec<u32> {
        // As they lie, until there is a page for one to be out of reach of: to
        // put them in order is a look at every one.
        let mut blocks = blocks;
        while !self.page.is_full()
            && let Some((&block, rest)) = blocks.split_first()
        {
            self.take(block);
            blocks = rest;
        }
        let seg = self.reading.seg;
        let (desc, folders) = (self.want.descending, self.folders);
        let zones = zone_order(&seg, field, desc, blocks, folders, &self.page);
        let mut opened = Vec::new();
        for &(reach, block) in &zones {
            if !self.page.admits(reach, block) {
                break;
            }
            self.take(block);
            opened.push(block);
        }
        opened.sort_unstable();
        let mut opened = opened.iter().peekable();
        let left = |block: &&u32| opened.next_if_eq(block).is_none();
        blocks.iter().filter(left).copied().collect()
    }

    /// Read one block, unless both the page and the count are known.
    #[inline]
    fn take(&mut self, block: u32) -> bool {
        if self.settled && self.elsewhere + self.reading.counted >= self.want.count_cap {
            self.stopped = true;
            return false;
        }
        let found = self.reading.matching(block);
        if !self.settled {
            self.place(block, found);
        }
        true
    }

    /// Hold what may be on the page of the rows a block found.
    #[inline]
    fn place(&mut self, block: u32, mut found: u32) {
        let from = block * BLOCK as u32;
        match self.by {
            By::Newest => {
                let need = self.want.offset + self.want.limit;
                let room = need - self.kept.len();
                self.kept.extend(places(found).take(room).map(|i| from + i));
                self.settled = self.kept.len() == need;
            }
            By::Oldest => {
                while found != 0 && !self.settled {
                    let i = found.ilog2();
                    found &= !(1 << i);
                    self.older(from + i);
                }
            }
            By::Number(field) => self.numbers(field, block, found),
            By::Key => self.keys(from, found),
        }
    }

    /// The dates come in order from the oldest on, but the paths within one from
    /// the last, and the merge wants the first: so all of the date the page ends
    /// on is kept.
    fn older(&mut self, row: u32) {
        let need = self.want.offset + self.want.limit;
        let when = self.reading.seg.num(Field::Mtime, row as usize);
        if self.kept.len() >= need && self.edge != Some(when) {
            self.settled = true;
            return;
        }
        self.kept.push(row);
        if self.kept.len() == need {
            self.edge = Some(when);
        }
    }

    /// **A folder sorts by what is under it**, where that is known: its own size
    /// is its entry table, which put every folder behind every larger file.
    fn numbers(&mut self, field: Field, block: u32, found: u32) {
        if found == 0 {
            return;
        }
        let cols = &self.reading.seg.cols;
        let mut values = [0; BLOCK];
        cols.decode(field, block as usize, &mut values);
        let dirs = match field {
            Field::Size if !self.folders.is_empty() => cols.flags(Field::IsDir, block as usize),
            _ => 0,
        };
        for i in places(found) {
            let row = block * BLOCK as u32 + i;
            let mut value = values[i as usize];
            if dirs >> i & 1 != 0
                && let Ok(at) = self.folders.binary_search_by_key(&row, |&(row, _)| row)
            {
                value = self.folders[at].1;
            }
            self.page.offer(&SortValue::Num(value), row);
        }
    }

    fn keys(&mut self, from: u32, found: u32) {
        let seg = self.reading.seg;
        for i in places(found) {
            let (row, at) = (from + i, (from + i) as usize);
            match self.want.sort {
                SortKey::Path => self.path(row),
                SortKey::Relevance => {
                    // Only what may be on the page is scored in full.
                    let name = self.reading.sieve.name(i as usize);
                    let steps = || seg.dirs.steps(seg.dir_id(at));
                    let score = relevance_from(name, &self.terms, self.page.floor(), steps);
                    if let Some(score) = score {
                        self.page.offer(&SortValue::Num(score), row);
                    }
                }
                sort => {
                    let name = self.reading.sieve.name(i as usize);
                    self.page.offer(&name_key(&seg, at, name, sort), row);
                }
            }
        }
    }

    fn path(&mut self, row: u32) {
        let seg = self.reading.seg;
        let dir = seg.dir_id(row as usize);
        if self.paths.beyond(dir) {
            return;
        }
        let key = self.paths.key(&seg, row as usize, dir);
        if self.page.offer(key, row)
            && let Some(SortValue::Text(last)) = self.page.last()
            && let Ok(last) = std::str::from_utf8(last)
        {
            self.paths.end_at(&seg.dirs, last, self.want.descending);
        }
    }

    pub(super) fn found(self) -> Found {
        let Reading { seg, .. } = &self.reading;
        let keyed = match self.by {
            // The merge cannot see the order of the rows, only what they sort by.
            By::Newest | By::Oldest => {
                let key = |row: u32| match self.want.sort {
                    SortKey::Modified => seg.num(Field::Mtime, row as usize),
                    _ => 0,
                };
                let kept = self.kept.iter();
                kept.map(|&row| (SortValue::Num(key(row)), row)).collect()
            }
            _ => self.page.rows(),
        };
        let found = Found {
            total: self.reading.counted as u64,
            early_exit: self.stopped,
            rows_visited: self.reading.visited,
            ..Found::default()
        };
        found.given(seg, &self.want, &self.terms, keyed)
    }
}
