//! Paged search results (`scour-page`) and a fixed slot pool (`Slots`) for the
//! phone's bottom-up list: rank 0 sits lowest, nearest the thumb, while older
//! ranks grow upwards.

use crate::thumbs::{From as ThumbFrom, Thumbs};
use crate::{FileRow, FileSlot};
use scour_core::Hit;
use slint::{Image, Model, ModelNotify, ModelTracker, Rgba8Pixel, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub(crate) use scour_page::SPAN;

/// Fixed number of row widgets kept alive in Slint across scrolling.
pub(crate) const POOL: usize = 40;
/// Sub-pixel `f32` coordinate ceiling at `58px` per row (`200_000 * 58 < 1.2e7`).
pub(crate) const MAX_ROWS: usize = 200_000;
/// Prefetch one adjacent page while a page fetch costs under 15 ms.
pub(crate) const CHEAP_US: u64 = 15_000;

/// One shared 1×1 transparent pixel so un-thumbed rows compare equal in Slint.
pub(crate) fn blank_image() -> Image {
    thread_local! {
        static BLANK: Image = {
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(1, 1);
            buf.make_mut_bytes().fill(0);
            Image::from_rgba8(buf)
        };
    }
    BLANK.with(Image::clone)
}

fn blank_row() -> FileRow {
    FileRow {
        thumb: blank_image(),
        ..FileRow::default()
    }
}

/// One indexed entry and its pre-formatted row.
pub(crate) struct Kept {
    pub hit: Hit,
    pub row: FileRow,
}

/// Virtual list length from a reply's count and page slice, capped to [`MAX_ROWS`].
pub(crate) fn length(
    counted: u64,
    offset: usize,
    got: usize,
    asked: usize,
    served: usize,
) -> usize {
    if got < asked && got < served {
        return (offset + got).min(MAX_ROWS);
    }
    let counted = usize::try_from(counted).unwrap_or(MAX_ROWS);
    counted.max(offset + got).min(MAX_ROWS)
}

/// First visual row of the `POOL`-sized slot window around `first..=last`.
pub(crate) fn window_from(first: usize, last: usize, len: usize) -> usize {
    if len <= POOL {
        return 0;
    }
    let first = first.min(len - 1);
    let last = last.max(first).min(len - 1);
    let vis = last - first + 1;
    let pad = POOL.saturating_sub(vis) / 2;
    first.saturating_sub(pad).min(len - POOL)
}

/// Paged `Hit` store and its Slint slot model.
pub(crate) struct FileList {
    pages: Rc<RefCell<scour_page::Pages<Kept>>>,
    slots: Rc<Slots>,
}

impl FileList {
    pub fn new() -> Self {
        let pages = Rc::new(RefCell::new(scour_page::Pages::default()));
        let slots = Rc::new(Slots {
            pages: Rc::clone(&pages),
            map: RefCell::new(vec![None; POOL]),
            from: Cell::new(0),
            touched: Cell::new(usize::MAX),
            notify: ModelNotify::default(),
        });
        Self { pages, slots }
    }

    pub fn slots(&self) -> Rc<Slots> {
        Rc::clone(&self.slots)
    }

    pub fn len(&self) -> usize {
        self.pages.borrow().total()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn served(&self) -> usize {
        self.pages.borrow().served()
    }

    /// One past the highest rank currently held in any cached page.
    pub fn held_to(&self) -> usize {
        let pages = self.pages.borrow();
        pages
            .pages()
            .map(|p| {
                p * SPAN
                    + (0..SPAN)
                        .take_while(|i| pages.at(p * SPAN + i).is_some())
                        .count()
            })
            .max()
            .unwrap_or(0)
    }

    /// Drop cached pages and shrink the list to zero.
    pub fn clear(&self) {
        let mut pages = self.pages.borrow_mut();
        pages.empty();
        pages.set_total(0);
        drop(pages);
        self.slots.place(0, 0);
    }

    /// Drop cached pages for a fresh query before its first page lands.
    pub fn reset_pages(&self) {
        self.pages.borrow_mut().empty();
    }

    /// Store `page` (`0`-based) and update the total length.
    pub fn put(&self, page: usize, rows: Vec<Kept>, total: usize) {
        let count = rows.len();
        self.pages.borrow_mut().put(page, rows, total);
        let from_rank = page * SPAN;
        self.slots.notify_ranks(from_rank, from_rank + count);
    }

    /// Adjust total length once `Request::Count` resolves an exact figure.
    pub fn set_total(&self, total: usize) {
        let total = total.min(MAX_ROWS).max(self.held_to());
        self.pages.borrow_mut().set_total(total);
    }

    pub fn hit_at(&self, rank: usize) -> Option<Hit> {
        self.pages.borrow().at(rank).map(|k| k.hit.clone())
    }

    pub fn holds_page(&self, page: usize) -> bool {
        self.pages.borrow().holds(page)
    }

    pub fn asking(&self, page: usize) {
        self.pages.borrow_mut().asking(page);
    }

    pub fn forget_asking(&self) {
        self.pages.borrow_mut().forget_asking();
    }

    /// Next page needed for visible visual range `first_vis..=last_vis`.
    pub fn next_page(&self, first_vis: usize, last_vis: usize, speculate: bool) -> Option<usize> {
        let len = self.len();
        if len == 0 {
            return None;
        }
        let first_vis = first_vis.min(len - 1);
        let last_vis = last_vis.max(first_vis).min(len - 1);
        let first_rank = (len - 1) - last_vis;
        let last_rank = (len - 1) - first_vis;
        self.pages
            .borrow()
            .next_page(first_rank, last_rank, speculate, false)
    }

    /// Position the `POOL` slots around `first_vis..=last_vis`, returning `slot_from`.
    pub fn place(&self, first_vis: usize, last_vis: usize) -> usize {
        let len = self.len();
        let from = window_from(first_vis, last_vis, len);
        self.slots.place(from, len);
        from
    }

    /// Position the `POOL` slots at the bottom of the list (`rank 0` in sight).
    pub fn place_bottom(&self) -> usize {
        let len = self.len();
        let from = len.saturating_sub(POOL);
        self.slots.place(from, len);
        from
    }

    /// Collect thumbnails needed for the visible visual range (margin first,
    /// lowest visible rank last so the LIFO worker decodes thumb-nearest first).
    pub fn wanted_thumbs(
        &self,
        first_vis: usize,
        last_vis: usize,
        thumbs: &mut Thumbs,
    ) -> Vec<(PathBuf, ThumbFrom)> {
        let len = self.len();
        if len == 0 {
            return Vec::new();
        }
        let first_vis = first_vis.min(len - 1);
        let last_vis = last_vis.max(first_vis).min(len - 1);
        let first_rank = (len - 1) - last_vis;
        let last_rank = (len - 1) - first_vis;
        let lo = first_rank.saturating_sub(4);
        let hi = (last_rank + 4).min(len - 1);
        let pages = self.pages.borrow();
        let mut ordered = Vec::with_capacity(hi - lo + 1);
        for r in (lo..first_rank).chain(((last_rank + 1)..=hi).rev()) {
            if let Some(k) = pages.at(r) {
                ordered.push(k.hit.clone());
            }
        }
        for r in (first_rank..=last_rank).rev() {
            if let Some(k) = pages.at(r) {
                ordered.push(k.hit.clone());
            }
        }
        thumbs.wanted(&ordered)
    }

    /// Attach a finished thumbnail to every cached row for `path` and notify visible slots.
    pub fn put_thumb(&self, path: &str, img: &Image) {
        self.change(path, |row| {
            row.thumb = img.clone();
            row.thumbed = true;
        });
    }

    /// Tick `path` in the picker, or take its tick away.
    pub fn choose(&self, path: &str, chosen: bool) {
        self.change(path, |row| row.chosen = chosen);
    }

    fn change(&self, path: &str, mut to: impl FnMut(&mut FileRow)) {
        let mut ranks = Vec::new();
        {
            let mut pages = self.pages.borrow_mut();
            let held: Vec<usize> = pages.pages().collect();
            for page in held {
                let Some(rows) = pages.rows_mut(page) else {
                    continue;
                };
                for (i, kept) in rows.iter_mut().enumerate() {
                    if kept.hit.path == path {
                        to(&mut kept.row);
                        ranks.push(page * SPAN + i);
                    }
                }
            }
        }
        for r in ranks {
            self.slots.notify_ranks(r, r + 1);
        }
    }
}

/// Fixed `POOL`-sized Slint model mapping `visual % POOL` to `(visual, rank)`.
pub(crate) struct Slots {
    pages: Rc<RefCell<scour_page::Pages<Kept>>>,
    map: RefCell<Vec<Option<(usize, usize)>>>,
    from: Cell<usize>,
    touched: Cell<usize>,
    notify: ModelNotify,
}

impl Slots {
    pub fn place(&self, from: usize, len: usize) {
        self.from.set(from);
        let count = len.min(POOL);
        let mut changed = Vec::new();
        {
            let mut map = self.map.borrow_mut();
            let mut wanted = [None; POOL];
            for v in from..from + count {
                let rank = (len - 1) - v;
                wanted[v % POOL] = Some((v, rank));
            }
            for (slot, want) in wanted.into_iter().enumerate() {
                if map[slot] != want {
                    map[slot] = want;
                    changed.push(slot);
                }
            }
        }
        for slot in changed {
            self.notify.row_changed(slot);
        }
    }

    pub fn notify_ranks(&self, rank_from: usize, rank_to: usize) {
        if rank_from >= rank_to {
            return;
        }
        let slots: Vec<usize> = self
            .map
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let (_, r) = (*m)?;
                (r >= rank_from && r < rank_to).then_some(i)
            })
            .collect();
        for slot in slots {
            self.notify.row_changed(slot);
        }
    }
}

impl Model for Slots {
    type Data = FileSlot;

    fn row_count(&self) -> usize {
        POOL
    }

    fn row_data(&self, slot: usize) -> Option<FileSlot> {
        let entry = *self.map.borrow().get(slot)?;
        let Some((visual, rank)) = entry else {
            return Some(FileSlot {
                rank: -1,
                visual: -1,
                file: blank_row(),
            });
        };
        let row = self.pages.borrow().at(rank).map(|k| k.row.clone());
        if let Some(file) = row {
            let page = rank / SPAN;
            if self.touched.get() != page {
                self.touched.set(page);
                self.pages.borrow_mut().touched(rank);
            }
            Some(FileSlot {
                rank: i32::try_from(rank).unwrap_or(-1),
                visual: i32::try_from(visual).unwrap_or(-1),
                file,
            })
        } else {
            Some(FileSlot {
                rank: -1,
                visual: i32::try_from(visual).unwrap_or(-1),
                file: blank_row(),
            })
        }
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{EntryId, Kind, Meta, SourceId};

    fn fake_kept(rank: usize) -> Kept {
        let path = format!("/storage/emulated/0/f_{rank}.txt");
        let hit = Hit {
            id: EntryId::path_hash(SourceId(1), &path),
            path,
            is_dir: false,
            kind: Kind::Doc,
            meta: Meta::UNKNOWN,
            under: None,
            found: Vec::new(),
            twins: 0,
        };
        let row = FileRow {
            name: format!("f_{rank}.txt").into(),
            thumb: blank_image(),
            ..FileRow::default()
        };
        Kept { hit, row }
    }

    #[test]
    fn bottom_up_places_rank_zero_lowest_and_reuses_slots_on_scroll() {
        let list = FileList::new();
        let page0: Vec<Kept> = (0..SPAN).map(fake_kept).collect();
        list.put(0, page0, 7_455);
        let from = list.place_bottom();
        assert_eq!(from, 7_455 - POOL);

        // Lowest visual row (7454) holds rank 0.
        let lowest = list.slots().row_data(7_454 % POOL).unwrap();
        assert_eq!((lowest.visual, lowest.rank), (7_454, 0));
        assert_eq!(lowest.file.name.as_str(), "f_0.txt");

        // Scrolling past the bottom cushion shifts the window by one row while
        // keeping overlapping rows in their exact slots.
        let kept_slot = 7_430 % POOL;
        let before = list.slots().row_data(kept_slot).unwrap();
        let next_from = list.place(7_426, 7_440);
        assert_eq!(next_from, 7_414);
        let after = list.slots().row_data(kept_slot).unwrap();
        assert_eq!((before.visual, before.rank), (after.visual, after.rank));

        // Visual row 7414 (rank 40) moved into slot 7414 % POOL.
        let incoming = list.slots().row_data(7_414 % POOL).unwrap();
        assert_eq!((incoming.visual, incoming.rank), (7_414, 40));
    }

    #[test]
    fn total_growth_by_pool_multiple_still_updates_visual_positions() {
        let list = FileList::new();
        let page0: Vec<Kept> = (0..SPAN).map(fake_kept).collect();
        list.put(0, page0, 1_000);
        list.place_bottom();
        assert_eq!(list.slots().row_data(999 % POOL).unwrap().visual, 999);

        // Grow by 6400 (an exact multiple of POOL = 40): rank 0 keeps the same
        // slot index (7399 % 40 == 999 % 40 == 39), and its visual index must update.
        list.set_total(7_400);
        list.place_bottom();
        let slot = list.slots().row_data(7_399 % POOL).unwrap();
        assert_eq!((slot.visual, slot.rank), (7_399, 0));
    }

    #[test]
    fn next_page_asks_upwards_from_bottom_visual_range() {
        let list = FileList::new();
        let page0: Vec<Kept> = (0..SPAN).map(fake_kept).collect();
        list.put(0, page0, 1_000);
        // Viewing visual 795..810 -> ranks 189..204 crosses into page 1.
        assert_eq!(list.next_page(795, 810, false), Some(1));
    }
}
