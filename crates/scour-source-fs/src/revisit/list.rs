//! The paths to look at again: by when that is due, and by when each was last
//! touched. Both are asked at every change there is, thousands a second in a
//! build, so neither is a search through all of them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use scour_core::{ChangeSink, SourceId};

/// How long to wait before each look, and there are only ever four.
/// The first is short because the file is probably still being written; the last
/// is a floor, so a mapping held for a week costs six `statx` calls an hour.
pub(super) const TIERS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// How many paths may be remembered at once — a megabyte or so.
/// The oldest goes when a new one arrives: least recently touched is least likely
/// to still be open.
const CAP: usize = 4_096;

/// What a path looked like when it was last examined, and who is to be told.
pub(super) struct Seen {
    pub id: SourceId,
    pub real_modes: bool,
    pub sink: Arc<dyn ChangeSink>,
    /// The two fields a mapped write can move, compared rather than trusted.
    pub size: u64,
    pub mtime: i64,
}

struct Kept {
    seen: Seen,
    tier: usize,
    next: Instant,
    /// Which touch of all of them was its last.
    touch: u64,
}

#[derive(Default)]
pub(super) struct List {
    paths: HashMap<Arc<str>, Kept>,
    /// Soonest first, the touch telling apart two of one moment.
    due: BTreeMap<(Instant, u64), Arc<str>>,
    /// Longest untouched first.
    touched: BTreeMap<u64, Arc<str>>,
    touches: u64,
    /// Until when the thread that looks is asleep; `None`, until it is woken.
    pub asleep: Option<Instant>,
}

impl List {
    /// Remember a path, or take one already remembered back to the first tier.
    /// Whether whoever sleeps until the next look has to be woken for it.
    pub fn note(&mut self, path: &str, seen: Seen, now: Instant) -> bool {
        let path = match self.paths.get_key_value(path) {
            Some((kept, _)) => Arc::clone(kept),
            None => Arc::from(path),
        };
        self.forget(&path);
        if self.paths.len() >= CAP
            && let Some((_, oldest)) = self.touched.pop_first()
        {
            self.forget(&oldest);
        }
        self.touches += 1;
        let (touch, next) = (self.touches, now + TIERS[0]);
        self.due.insert((next, touch), Arc::clone(&path));
        self.touched.insert(touch, Arc::clone(&path));
        let kept = Kept {
            seen,
            tier: 0,
            next,
            touch,
        };
        self.paths.insert(path, kept);
        self.asleep.is_none_or(|until| next < until)
    }

    pub fn forget(&mut self, path: &str) {
        if let Some(kept) = self.paths.remove(path) {
            self.due.remove(&(kept.next, kept.touch));
            self.touched.remove(&kept.touch);
        }
    }

    pub fn get_mut(&mut self, path: &str) -> Option<&mut Seen> {
        self.paths.get_mut(path).map(|kept| &mut kept.seen)
    }

    /// The paths due by now, each moved to its next tier, so a slow look cannot
    /// start twice.
    pub fn take_due(&mut self, now: Instant, out: &mut Vec<Arc<str>>) {
        while let Some(first) = self.due.first_entry()
            && first.key().0 <= now
        {
            let ((_, touch), path) = first.remove_entry();
            if let Some(kept) = self.paths.get_mut(&path) {
                kept.tier = (kept.tier + 1).min(TIERS.len() - 1);
                kept.next = now + TIERS[kept.tier];
                self.due.insert((kept.next, touch), Arc::clone(&path));
            }
            out.push(path);
        }
    }

    /// When the first of them is due.
    pub fn next(&self) -> Option<Instant> {
        self.due.first_key_value().map(|((at, _), _)| *at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Discard;
    impl ChangeSink for Discard {
        fn emit(&self, _: scour_core::Change) {}
    }

    fn seen() -> Seen {
        Seen {
            id: SourceId(0),
            real_modes: true,
            sink: Arc::new(Discard),
            size: 0,
            mtime: 0,
        }
    }

    fn due(list: &mut List, now: Instant) -> Vec<String> {
        let mut out = Vec::new();
        list.take_due(now, &mut out);
        out.iter().map(|p| p.to_string()).collect()
    }

    /// Four looks and then a floor: a week-old mapping is still examined.
    #[test]
    fn the_clock_widens_and_then_stops_widening() {
        let (mut list, began) = (List::default(), Instant::now());
        list.note("/a", seen(), began);
        let (mut now, mut waits) = (began, Vec::new());
        for _ in 0..8 {
            let next = list.next().expect("a look");
            assert!(due(&mut list, next - Duration::from_millis(1)).is_empty());
            assert_eq!(due(&mut list, next), ["/a"]);
            waits.push((next - now).as_secs());
            now = next;
        }
        assert_eq!(waits, [5, 30, 120, 600, 600, 600, 600, 600]);
    }

    /// The longest untouched makes room, however often it was looked at since,
    /// and a touch is a new start.
    #[test]
    fn the_longest_untouched_makes_room() {
        let (mut list, now) = (List::default(), Instant::now());
        for i in 0..CAP {
            list.note(&format!("/{i}"), seen(), now);
        }
        assert_eq!(due(&mut list, now + TIERS[0]).len(), CAP);
        list.note("/0", seen(), now + TIERS[0]);
        list.note("/new", seen(), now + TIERS[0]);
        assert_eq!(list.paths.len(), CAP);
        assert!(list.get_mut("/0").is_some() && list.get_mut("/new").is_some());
        assert!(list.get_mut("/1").is_none(), "the longest untouched");
        assert_eq!(due(&mut list, now + TIERS[0] * 2), ["/0", "/new"]);
        list.forget("/new");
        assert!(list.get_mut("/new").is_none());
        assert_eq!((list.due.len(), list.touched.len()), (CAP - 1, CAP - 1));
    }

    /// Only a look sooner than the one slept for wakes who sleeps.
    #[test]
    fn a_later_look_wakes_nobody() {
        let (mut list, now) = (List::default(), Instant::now());
        assert!(list.note("/a", seen(), now), "asleep until woken");
        list.asleep = list.next();
        assert!(!list.note("/b", seen(), now + Duration::from_secs(1)));
        list.asleep = Some(now + TIERS[3]);
        assert!(list.note("/b", seen(), now + Duration::from_secs(1)));
    }
}
