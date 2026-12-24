//! The page a walk holds while it goes: the rows that may still be on it.

use super::*;
use crate::columns::BLOCK;
use std::cmp::Ordering;

/// Rows with what they sort by, a page's worth and not a corpus's: one of every
/// match was 90 MB over two million rows.
pub(super) struct Page {
    need: usize,
    descending: bool,
    keyed: Vec<(SortValue, u32)>,
    /// The length at which they are cut back to a page: twice what was left the
    /// last time, so a row costs the same however many there are.
    full: usize,
    /// The last row of the page as it was then, once there is a page. It only
    /// gets better, so what it refuses is refused for good.
    bar: Option<(SortValue, u32)>,
}

impl Page {
    /// A page of one row at least.
    pub(super) fn of(need: usize, descending: bool) -> Page {
        Page {
            need,
            descending,
            keyed: Vec::new(),
            full: need,
            bar: None,
        }
    }

    /// One with nothing on it yet, that refuses what this one does.
    pub(super) fn another(&self) -> Page {
        Page {
            bar: self.bar.clone(),
            ..Page::of(self.need, self.descending)
        }
    }

    /// Hold a row if it may still be on the page; whether the page ends elsewhere
    /// now. Refused before its key is copied, which for a path is a string.
    #[inline]
    pub(super) fn offer(&mut self, key: &SortValue, row: u32) -> bool {
        if self.refuses(key, row) {
            return false;
        }
        self.keyed.push((key.clone(), row));
        let full = self.keyed.len() >= self.full;
        if full {
            self.cut();
            self.full = self.keyed.len() * 2;
            self.bar = Some(self.keyed[self.need - 1].clone());
        }
        full
    }

    /// What its last row sorts by, once there is a page.
    pub(super) fn last(&self) -> Option<&SortValue> {
        self.bar.as_ref().map(|(key, _)| key)
    }

    fn refuses(&self, key: &SortValue, row: u32) -> bool {
        let Some((last, at)) = &self.bar else {
            return false;
        };
        let order = match self.descending {
            true => last.cmp(key),
            false => key.cmp(last),
        };
        // The row tells equal ones apart only where the key is all there is.
        order.is_gt() || order.is_eq() && last.is_whole() && row > *at
    }

    /// The least a row has to score, for a page by relevance.
    pub(super) fn floor(&self) -> i64 {
        match self.last() {
            Some(SortValue::Num(last)) if self.descending => *last,
            _ => i64::MIN,
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.bar.is_some()
    }

    /// Whether a row of this block may still be on the page, the best number it
    /// holds being `reach` as [`zone_key`] puts it: smaller is better.
    pub(super) fn admits(&self, reach: i64, block: u32) -> bool {
        match &self.bar {
            Some((SortValue::Num(last), row)) => {
                let last = zone_key(*last, self.descending);
                reach < last || reach == last && *row as usize >= block as usize * BLOCK
            }
            _ => true,
        }
    }

    /// The order a page is chosen in: the key, then the row. Rows are stored
    /// newest first with the path breaking that, as the merge breaks a tie.
    fn order(&self) -> impl Fn(&(SortValue, u32), &(SortValue, u32)) -> Ordering + use<> {
        let descending = self.descending;
        move |a, b| match descending {
            true => b.0.cmp(&a.0).then(a.1.cmp(&b.1)),
            false => a.0.cmp(&b.0).then(a.1.cmp(&b.1)),
        }
    }

    /// Leave only what can still be on the page, its last row in its place.
    ///
    /// Where that has only the beginning of a name for a key, all that begin
    /// alike stay too: the rest of their names decides among them, and a page
    /// cut at exactly `need` is plausible and wrong.
    fn cut(&mut self) {
        let last = self.need - 1;
        if self.keyed.len() <= last {
            return;
        }
        let order = self.order();
        self.keyed.select_nth_unstable_by(last, order);
        let mut end = self.need;
        if !self.keyed[last].0.is_whole() {
            for i in self.need..self.keyed.len() {
                if self.keyed[i].0 == self.keyed[last].0 {
                    self.keyed.swap(end, i);
                    end += 1;
                }
            }
        }
        self.keyed.truncate(end);
    }

    /// What is left of them, in no order.
    pub(super) fn rows(mut self) -> Vec<(SortValue, u32)> {
        self.cut();
        self.keyed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is held is what sorting every row would have put on the page, with
    /// the rows that begin alike where the page ends; and a block that is not
    /// admitted has nothing to add.
    #[test]
    fn the_page_held_is_the_page_of_all_of_them() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % below
        };
        for round in 0..400 {
            let (need, descending) = (1 + next(40) as usize, round % 2 == 0);
            let mut page = Page::of(need, descending);
            let mut all: Vec<(SortValue, u32)> = Vec::new();
            for block in 0..1 + next(12) as u32 {
                let rows = block * BLOCK as u32..(block + 1) * BLOCK as u32;
                let named = round % 3 == 0;
                let keyed = rows.map(|row| {
                    let value = next(30);
                    // Even ones are whole names, odd ones the beginning of one.
                    let key = match named {
                        true => SortValue::Head(u128::from(value) << 8 | u128::from(value % 2)),
                        false => SortValue::Num(value as i64 - 15),
                    };
                    (key, row)
                });
                let keyed: Vec<_> = keyed.collect();
                let best = keyed.iter().filter_map(|(key, _)| match key {
                    SortValue::Num(value) => Some(zone_key(*value, descending)),
                    _ => None,
                });
                let reach = best.min().unwrap_or(i64::MIN);
                if page.admits(reach, block) {
                    for (key, row) in &keyed {
                        page.offer(key, *row);
                    }
                }
                all.extend(keyed);
            }
            all.sort_by(|a, b| {
                let keys = match descending {
                    true => b.0.cmp(&a.0),
                    false => a.0.cmp(&b.0),
                };
                keys.then(a.1.cmp(&b.1))
            });
            let last = all[need.min(all.len()) - 1].0.clone();
            let mut want = need.min(all.len());
            while !last.is_whole() && all.get(want).is_some_and(|(key, _)| *key == last) {
                want += 1;
            }
            let mut got = page.rows();
            got.sort_by_key(|(_, row)| *row);
            all.truncate(want);
            all.sort_by_key(|(_, row)| *row);
            assert_eq!(got, all, "{need} rows, descending: {descending}");
        }
    }
}
