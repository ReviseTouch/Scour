//! Virtualized horizontal strip of the open file's sibling entries in `Peek`.
//! Reads directories and archive folders off the UI thread, caches the active
//! folder across sibling steps, and keeps a fixed `POOL` of Slint card slots.

use crate::list::blank_image;
use crate::thumbs::{From as ThumbFrom, Thumbs};
use crate::{DirSlot, Peek, Phone, with};
use scour_core::{EntryId, Hit, Meta, SourceId};
use scour_explorer::{Entry, Sort};
use slint::{ComponentHandle, Image, Model, ModelNotify, ModelTracker, SharedString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Fixed number of folder-strip cards kept alive in Slint across horizontal scrolling.
pub(crate) const POOL: usize = 24;

static DIR_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DirKey {
    Disk(PathBuf),
    Archive { archive: PathBuf, inner_dir: String },
}

struct Item {
    hit: Hit,
    name: SharedString,
    badge: SharedString,
    tint: slint::Brush,
    thumb: Option<Image>,
}

#[derive(Default)]
struct Held {
    key: Option<DirKey>,
    items: Vec<Item>,
    active: Option<usize>,
}

/// Cached sibling listing and its fixed-size Slint slot model.
pub(crate) struct PeekDir {
    held: Rc<RefCell<Held>>,
    slots: Rc<DirSlots>,
}

impl PeekDir {
    pub fn new() -> Self {
        let held = Rc::new(RefCell::new(Held::default()));
        let slots = Rc::new(DirSlots {
            held: Rc::clone(&held),
            map: RefCell::new(vec![None; POOL]),
            notify: ModelNotify::default(),
        });
        Self { held, slots }
    }

    pub fn slots(&self) -> Rc<DirSlots> {
        Rc::clone(&self.slots)
    }

    pub fn len(&self) -> usize {
        self.held.borrow().items.len()
    }

    pub fn hit_at(&self, idx: usize) -> Option<Hit> {
        self.held.borrow().items.get(idx).map(|it| it.hit.clone())
    }

    /// Nearest previewable non-folder sibling in direction `by` (`-1` or `+1`).
    pub fn step_file(&self, from: usize, by: isize) -> Option<(usize, Hit)> {
        let held = self.held.borrow();
        let len = held.items.len();
        if len == 0 || by == 0 {
            return None;
        }
        let mut i = from.checked_add_signed(by)?;
        while i < len {
            let hit = &held.items[i].hit;
            if !hit.is_dir {
                return Some((i, hit.clone()));
            }
            match i.checked_add_signed(by) {
                Some(next) => i = next,
                None => break,
            }
        }
        None
    }

    /// Drops the cached folder key so the next `sync` re-reads from disk.
    pub fn invalidate(&self) {
        self.held.borrow_mut().key = None;
    }

    pub fn clear(&self, p: &Peek) {
        DIR_GEN.fetch_add(1, Ordering::SeqCst);
        {
            let mut held = self.held.borrow_mut();
            held.key = None;
            held.items.clear();
            held.active = None;
        }
        self.slots.place(0, 0);
        p.set_dir_slot_from(0);
        p.set_dir_now(-1);
        p.set_dir_rows(0);
        p.set_dir_on(false);
    }

    pub fn place(&self, first: usize, last: usize) -> usize {
        let len = self.len();
        let from = window_from(first, last, len);
        self.slots.place(from, len);
        from
    }

    fn place_around(
        &self,
        active: Option<usize>,
        thumbs: &mut Thumbs,
    ) -> (usize, Vec<(PathBuf, ThumbFrom)>) {
        let len = self.len();
        if len == 0 {
            return (0, Vec::new());
        }
        let center = active.unwrap_or(0).min(len - 1);
        let first = center.saturating_sub(6);
        let last = (center + 6).min(len - 1);
        let from = self.place(first, last);
        let wanted = self.wanted_thumbs(first, last, thumbs);
        (from, wanted)
    }

    /// Visible disk files needing thumbnails, ordered edge-to-center so the
    /// LIFO worker decodes the centered file and its neighbors first.
    pub fn wanted_thumbs(
        &self,
        first: usize,
        last: usize,
        thumbs: &mut Thumbs,
    ) -> Vec<(PathBuf, ThumbFrom)> {
        let held = self.held.borrow();
        let len = held.items.len();
        if len == 0 {
            return Vec::new();
        }
        let first = first.min(len - 1);
        let last = last.max(first).min(len - 1);
        let lo = first.saturating_sub(3);
        let hi = (last + 3).min(len - 1);
        let center = held.active.unwrap_or((first + last) / 2);
        let mut indices: Vec<usize> = (lo..=hi).collect();
        indices.sort_by_key(|&i| std::cmp::Reverse(i.abs_diff(center)));
        let ordered: Vec<Hit> = indices
            .into_iter()
            .filter_map(|i| {
                let hit = &held.items[i].hit;
                (!hit.is_dir && scour_core::path::split_archive_member(&hit.path).is_none())
                    .then(|| hit.clone())
            })
            .collect();
        thumbs.wanted(&ordered)
    }

    pub fn put_thumb(&self, path: &str, img: &Image) {
        let mut matched = Vec::new();
        {
            let mut held = self.held.borrow_mut();
            for (i, item) in held.items.iter_mut().enumerate() {
                if item.hit.path == path {
                    item.thumb = Some(img.clone());
                    matched.push(i);
                }
            }
        }
        for idx in matched {
            self.slots.notify_index(idx);
        }
    }
}

/// First index of the `POOL`-sized window around `first..=last`.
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

pub(crate) struct DirSlots {
    held: Rc<RefCell<Held>>,
    map: RefCell<Vec<Option<usize>>>,
    notify: ModelNotify,
}

impl DirSlots {
    pub fn place(&self, from: usize, len: usize) {
        let count = len.min(POOL);
        let mut changed = Vec::new();
        {
            let mut map = self.map.borrow_mut();
            let mut wanted = [None; POOL];
            for idx in from..from + count {
                wanted[idx % POOL] = Some(idx);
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

    pub fn notify_index(&self, idx: usize) {
        let slot = idx % POOL;
        if self.map.borrow().get(slot).copied().flatten() == Some(idx) {
            self.notify.row_changed(slot);
        }
    }
}

impl Model for DirSlots {
    type Data = DirSlot;

    fn row_count(&self) -> usize {
        POOL
    }

    fn row_data(&self, slot: usize) -> Option<DirSlot> {
        let Some(idx) = *self.map.borrow().get(slot)? else {
            return Some(blank_slot());
        };
        let held = self.held.borrow();
        let Some(item) = held.items.get(idx) else {
            return Some(blank_slot());
        };
        Some(DirSlot {
            idx: i32::try_from(idx).unwrap_or(-1),
            name: item.name.clone(),
            dir: item.hit.is_dir,
            badge: item.badge.clone(),
            tint: item.tint.clone(),
            thumb: item.thumb.clone().unwrap_or_else(blank_image),
            thumbed: item.thumb.is_some(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

fn blank_slot() -> DirSlot {
    DirSlot {
        idx: -1,
        thumb: blank_image(),
        ..DirSlot::default()
    }
}

pub(crate) fn dir_key_of(hit_path: &str) -> Option<(DirKey, String)> {
    if let Some((arch, inner)) = scour_core::path::split_archive_member(hit_path) {
        let inner = inner.trim_end_matches('/');
        let (inner_dir, name) = match inner.rsplit_once('/') {
            Some((d, n)) => (d.to_owned(), n.to_owned()),
            None => (String::new(), inner.to_owned()),
        };
        return (!name.is_empty()).then_some((
            DirKey::Archive {
                archive: PathBuf::from(arch),
                inner_dir,
            },
            name,
        ));
    }
    let path = Path::new(hit_path);
    let name = path.file_name()?.to_string_lossy().into_owned();
    let dir = path.parent()?.to_path_buf();
    (!dir.as_os_str().is_empty()).then_some((DirKey::Disk(dir), name))
}

fn filter_and_sort(mut entries: Vec<Entry>, target_name: &str) -> Vec<Entry> {
    entries.retain(|e| !e.hidden() || e.name == target_name);
    scour_explorer::order(&mut entries, Sort::Name, false);
    entries
}

fn read_entries(key: &DirKey, target_name: &str) -> Vec<Entry> {
    let entries = match key {
        DirKey::Disk(dir) => scour_explorer::read_folder(dir).unwrap_or_default(),
        DirKey::Archive { archive, inner_dir } => scour_archive::list(archive)
            .map(|members| scour_explorer::archive_children(archive, &members, inner_dir))
            .unwrap_or_default(),
    };
    filter_and_sort(entries, target_name)
}

fn item_from_entry(e: Entry, thumbs: &Thumbs) -> Item {
    let full_path = match &e.inner {
        Some(inner) => scour_core::path::join_archive_member(&e.path.to_string_lossy(), inner),
        None => e.path.to_string_lossy().into_owned(),
    };
    let ext = e.ext();
    let kind = scour_core::kind_of(e.dir, &e.name, 0);
    let badge = if e.dir {
        SharedString::default()
    } else {
        scour_ui::format::badge_of(&e.name).into()
    };
    let tint = crate::files::tint(&ext, e.dir);
    let thumb = thumbs.get(&full_path);
    let hit = Hit {
        id: EntryId::path_hash(SourceId(0), &full_path),
        path: full_path,
        is_dir: e.dir,
        kind,
        meta: Meta {
            size: i64::try_from(e.size).unwrap_or(i64::MAX),
            mtime: e.modified.unwrap_or(0),
            ..Meta::UNKNOWN
        },
        under: None,
        found: Vec::new(),
        twins: 0,
    };
    Item {
        hit,
        name: e.name.into(),
        badge,
        tint,
        thumb,
    }
}

/// Synchronizes the preview's folder strip with `State::peek`.
pub(crate) fn sync(w: &Phone) {
    let p = w.global::<Peek>();
    let Some((enabled, hit_path)) = with(|s| {
        (
            s.settings.folder_strip,
            s.peek.as_ref().map(|pk| pk.hit.path.clone()),
        )
    }) else {
        return;
    };
    let Some(hit_path) = hit_path.filter(|_| enabled) else {
        with(|s| s.peek_dir.clear(&p));
        return;
    };
    let Some((key, target_name)) = dir_key_of(&hit_path) else {
        with(|s| s.peek_dir.clear(&p));
        return;
    };
    // Reserve the strip's 74px height synchronously on frame 0 so `body` never
    // resizes or jumps when the background folder read finishes.
    p.set_dir_on(true);
    let cached = with(|s| {
        let same = {
            let held = s.peek_dir.held.borrow();
            held.key.as_ref() == Some(&key) && !held.items.is_empty()
        };
        if !same {
            return None;
        }
        let (len, active) = {
            let mut held = s.peek_dir.held.borrow_mut();
            let active = held.items.iter().position(|it| it.hit.path == hit_path);
            held.active = active;
            (held.items.len(), active)
        };
        let (from, wanted) = s.peek_dir.place_around(active, &mut s.thumbs);
        Some((len, active, from, wanted))
    })
    .flatten();
    if let Some((len, active, from, wanted)) = cached {
        apply_strip_ui(w, &p, len, active, from);
        crate::request_thumbs(w, wanted);
        return;
    }

    let dgen = DIR_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    p.set_dir_rows(0);
    p.set_dir_now(-1);
    let weak = w.as_weak();
    let ask_key = key.clone();
    std::thread::spawn(move || {
        let entries = read_entries(&ask_key, &target_name);
        let _ = weak.upgrade_in_event_loop(move |w| {
            if DIR_GEN.load(Ordering::SeqCst) != dgen {
                return;
            }
            let p = w.global::<Peek>();
            let applied = with(|s| {
                if !s.settings.folder_strip {
                    return None;
                }
                let cur_path = s.peek.as_ref()?.hit.path.clone();
                let (cur_key, _) = dir_key_of(&cur_path)?;
                if cur_key != key {
                    return None;
                }
                let items: Vec<Item> = entries
                    .into_iter()
                    .map(|e| item_from_entry(e, &s.thumbs))
                    .collect();
                if items.is_empty() {
                    s.peek_dir.clear(&p);
                    return None;
                }
                let active = items.iter().position(|it| it.hit.path == cur_path);
                let len = items.len();
                {
                    let mut held = s.peek_dir.held.borrow_mut();
                    held.key = Some(key);
                    held.items = items;
                    held.active = active;
                }
                let (from, wanted) = s.peek_dir.place_around(active, &mut s.thumbs);
                Some((len, active, from, wanted))
            })
            .flatten();
            if let Some((len, active, from, wanted)) = applied {
                apply_strip_ui(&w, &p, len, active, from);
                crate::request_thumbs(&w, wanted);
            }
        });
    });
}

fn apply_strip_ui(w: &Phone, p: &Peek, len: usize, active: Option<usize>, from: usize) {
    p.set_dir_slot_from(i32::try_from(from).unwrap_or(0));
    p.set_dir_now(active.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    p.set_dir_rows(i32::try_from(len).unwrap_or(i32::MAX));
    p.set_dir_turn(p.get_dir_turn().wrapping_add(1));
    crate::peek::refresh_dir_nav(w);
}

/// Handles horizontal scrolling of the folder strip.
pub(crate) fn on_moved(w: &Phone, first: i32, last: i32) {
    if first < 0 || last < 0 {
        return;
    }
    let (first, last) = (first as usize, last as usize);
    let Some((from, wanted)) = with(|s| {
        if s.peek_dir.len() == 0 {
            return None;
        }
        let from = s.peek_dir.place(first, last);
        let wanted = s.peek_dir.wanted_thumbs(first, last, &mut s.thumbs);
        Some((from, wanted))
    })
    .flatten() else {
        return;
    };
    let p = w.global::<Peek>();
    if p.get_dir_slot_from() != from as i32 {
        p.set_dir_slot_from(i32::try_from(from).unwrap_or(0));
    }
    crate::request_thumbs(w, wanted);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from(format!("/storage/emulated/0/Docs/{name}")),
            inner: None,
            dir,
            link: false,
            size: 12,
            modified: Some(1_700_000_000),
        }
    }

    #[test]
    fn hidden_entries_are_skipped_unless_target_itself_is_hidden() {
        let raw = vec![
            entry(".thumbnails", true),
            entry(".secret.txt", false),
            entry("img_10.jpg", false),
            entry("img_2.jpg", false),
            entry("Albums", true),
        ];
        let normal = filter_and_sort(raw.clone(), "img_2.jpg");
        let names: Vec<&str> = normal.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Albums", "img_2.jpg", "img_10.jpg"]);

        let hidden_target = filter_and_sort(raw, ".secret.txt");
        let names: Vec<&str> = hidden_target.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Albums", ".secret.txt", "img_2.jpg", "img_10.jpg"]);
    }

    #[test]
    fn slot_pool_windows_large_folder_and_steps_across_files_only() {
        let dir = PeekDir::new();
        let thumbs = Thumbs::default();
        let mut items = vec![item_from_entry(entry("Sub", true), &thumbs)];
        for i in 0..2_000 {
            items.push(item_from_entry(
                entry(&format!("f_{i:04}.jpg"), false),
                &thumbs,
            ));
        }
        {
            let mut held = dir.held.borrow_mut();
            held.key = Some(DirKey::Disk(PathBuf::from("/storage/emulated/0/Docs")));
            held.items = items;
            held.active = Some(1);
        }
        // Index 0 is a subfolder, so stepping backward from the first file stops.
        assert!(dir.step_file(1, -1).is_none());
        assert_eq!(dir.step_file(1, 1).unwrap().0, 2);

        let from = dir.place(997, 1_003);
        assert_eq!(from, window_from(997, 1_003, 2_001));
        let card = dir.slots().row_data(1_000 % POOL).unwrap();
        assert_eq!(card.idx, 1_000);
        assert_eq!(card.name.as_str(), "f_0999.jpg");
    }
}
