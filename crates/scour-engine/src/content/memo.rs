//! What a reading learnt of each file it read, so the same query read again
//! over a moved index opens only the files that changed.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use scour_core::{FoundLine, Hit};
use scour_grep::Skip;

/// A file as the index described it when it was read: its path, size and
/// modification time, as one number.
pub(super) fn key(hit: &Hit) -> u64 {
    let mut h = DefaultHasher::new();
    hit.path.hash(&mut h);
    hit.meta.size.hash(&mut h);
    hit.meta.mtime.hash(&mut h);
    h.finish()
}

/// What reading one file came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    Clean,
    Skipped(Skip),
    Found(Vec<FoundLine>),
}

/// Verdicts as a reading records them: a key each, a find's lines left in
/// its row.
#[derive(Debug, Default)]
pub(super) struct Learnt {
    clean: Vec<u64>,
    skipped: Vec<(u64, Skip)>,
    found: Vec<u64>,
}

impl Learnt {
    /// A verdict reached by reading at `read_at`, unix seconds. Kept only for
    /// a file last changed two seconds before: a later change moves its time.
    pub(super) fn note(&mut self, hit: &Hit, read_at: i64, verdict: &Verdict) {
        if hit.meta.mtime < read_at - 1 {
            self.keep(key(hit), verdict);
        }
    }

    /// A verdict already trusted, carried into a reading done again. A skip
    /// that a setting, a reader installed or a download can undo is not kept.
    pub(super) fn keep(&mut self, key: u64, verdict: &Verdict) {
        match verdict {
            Verdict::Clean => self.clean.push(key),
            Verdict::Skipped(Skip::TooBig | Skip::NoReader | Skip::Locked | Skip::Offline) => {}
            Verdict::Skipped(why) => self.skipped.push((key, *why)),
            Verdict::Found(_) => self.found.push(key),
        }
    }

    pub(super) fn append(&mut self, other: &mut Learnt) {
        self.clean.append(&mut other.clean);
        self.skipped.append(&mut other.skipped);
        self.found.append(&mut other.found);
    }
}

/// An earlier reading's verdicts, to be looked up. Eight bytes a clean file.
#[derive(Debug, Default)]
pub(super) struct Memo {
    clean: Vec<u64>,
    skipped: HashMap<u64, Skip>,
    found: HashMap<u64, Vec<FoundLine>>,
}

impl Memo {
    /// `hits` are the rows the reading found, which hold the lines.
    pub(super) fn of(learnt: Learnt, hits: &[Hit]) -> Memo {
        let Learnt {
            mut clean,
            skipped,
            mut found,
        } = learnt;
        clean.sort_unstable();
        clean.dedup();
        found.sort_unstable();
        let found = hits
            .iter()
            .map(|hit| (key(hit), hit))
            .filter(|(k, _)| found.binary_search(k).is_ok())
            .map(|(k, hit)| (k, hit.found.clone()))
            .collect();
        Memo {
            clean,
            skipped: skipped.into_iter().collect(),
            found,
        }
    }

    pub(super) fn get(&self, key: u64) -> Option<Verdict> {
        if self.clean.binary_search(&key).is_ok() {
            return Some(Verdict::Clean);
        }
        if let Some(why) = self.skipped.get(&key) {
            return Some(Verdict::Skipped(*why));
        }
        self.found
            .get(&key)
            .map(|lines| Verdict::Found(lines.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{EntryId, Kind, Meta, SourceId};

    fn file(path: &str, size: i64, mtime: i64) -> Hit {
        Hit {
            id: EntryId::path_hash(SourceId(0), path),
            path: path.to_owned(),
            is_dir: false,
            kind: Kind::File,
            meta: Meta {
                size,
                mtime,
                ..Meta::UNKNOWN
            },
            under: None,
            found: Vec::new(),
            twins: 0,
        }
    }

    #[test]
    fn a_verdict_holds_only_while_the_file_looks_the_same() {
        let mut learnt = Learnt::default();
        let (clean, skipped) = (file("/a", 5, 100), file("/b", 9, 100));
        let mut found = file("/c", 7, 100);
        found.found = vec![FoundLine {
            line: Some(1),
            text: "x".into(),
            at: (0, 1),
            marks: Vec::new(),
        }];
        learnt.note(&clean, 200, &Verdict::Clean);
        learnt.note(&skipped, 200, &Verdict::Skipped(Skip::Binary));
        let big = file("/e", 1 << 40, 100);
        learnt.note(&big, 200, &Verdict::Skipped(Skip::TooBig));
        learnt.note(&found, 200, &Verdict::Found(found.found.clone()));
        let memo = Memo::of(learnt, std::slice::from_ref(&found));
        assert_eq!(memo.get(key(&clean)), Some(Verdict::Clean));
        assert_eq!(
            memo.get(key(&skipped)),
            Some(Verdict::Skipped(Skip::Binary))
        );
        assert_eq!(memo.get(key(&big)), None, "a raised bound reads it");
        assert_eq!(
            memo.get(key(&found)),
            Some(Verdict::Found(found.found.clone()))
        );
        assert_eq!(memo.get(key(&file("/a", 6, 100))), None, "grew");
        assert_eq!(memo.get(key(&file("/a", 5, 101))), None, "touched");
        assert_eq!(memo.get(key(&file("/d", 5, 100))), None, "another file");
    }

    #[test]
    fn a_file_changed_in_the_second_it_was_read_is_not_trusted() {
        let mut learnt = Learnt::default();
        let hit = file("/a", 5, 199);
        learnt.note(&hit, 200, &Verdict::Clean);
        learnt.note(&file("/b", 5, 200), 200, &Verdict::Clean);
        let memo = Memo::of(learnt, &[]);
        assert_eq!(memo.get(key(&hit)), None);
        assert_eq!(memo.get(key(&file("/b", 5, 200))), None);
        let mut learnt = Learnt::default();
        learnt.note(&file("/a", 5, 198), 200, &Verdict::Clean);
        assert_eq!(
            Memo::of(learnt, &[]).get(key(&file("/a", 5, 198))),
            Some(Verdict::Clean)
        );
    }
}
