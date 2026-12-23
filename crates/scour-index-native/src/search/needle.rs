//! Finding a term in a name or a path: the bytes, their folded twin, and a set
//! of folders.

use super::*;
use crate::names::Folded;
use crate::parts::search_threads;
use memchr::memmem::Finder;
use scour_core::text::{DefaultFolder, Folder};

/// A term as a name is to be spelled, and as its fold then is.
#[derive(Debug, Clone)]
pub(super) struct Spelled {
    pub(super) want: Needle,
    pub(super) folded: Needle,
}

/// A needle the query owns, prepared once: `str::contains` constructs a Two-Way
/// searcher on every call, and folding the row into a buffer before searching
/// keeps SIMD on both the fold and the search.
#[derive(Debug, Clone)]
pub struct Needle {
    finder: Finder<'static>,
}

impl Needle {
    /// No name holds a NUL, where a block's names meet: a term that asks for one
    /// asks for a byte no text has.
    pub(super) fn new(needle: &str) -> Needle {
        let bytes = needle.bytes().map(|b| if b == 0 { 0xff } else { b });
        Needle::of(&bytes.collect::<Vec<u8>>())
    }

    fn of(bytes: &[u8]) -> Needle {
        Needle {
            finder: Finder::new(bytes).into_owned(),
        }
    }

    /// Is the needle in this **already folded** text?
    pub(super) fn found_in(&self, folded: &[u8]) -> bool {
        self.finder.find(folded).is_some()
    }

    /// Where the needle first is in this folded text.
    #[inline]
    pub(super) fn place_in(&self, folded: &[u8]) -> Option<usize> {
        self.finder.find(folded)
    }

    /// The needle as the parser folded it — what the trigram index is keyed on.
    pub(super) fn folded(&self) -> &[u8] {
        self.finder.needle()
    }
}

/// What a name ends with, held with the NUL that ends a name in the arena: a
/// block of names is searched for it as for any other term.
#[derive(Debug, Clone)]
pub(super) struct Ending(Needle);

impl Ending {
    pub(super) fn new(end: &str) -> Ending {
        let mut closed = Needle::new(end).folded().to_vec();
        closed.push(0);
        Ending(Needle::of(&closed))
    }

    pub(super) fn closed(&self) -> &Needle {
        &self.0
    }

    pub(super) fn bytes(&self) -> &[u8] {
        let closed = self.0.folded();
        &closed[..closed.len() - 1]
    }
}

/// A wildcard pattern and what stands between its wildcards. A name that
/// matches holds every piece, which a block of names is asked first.
#[derive(Debug, Clone)]
pub(super) struct Wild {
    pub(super) pattern: String,
    /// The longest first: it leaves the fewest names.
    pub(super) pieces: Vec<Needle>,
}

impl Wild {
    pub(super) fn new(pattern: String) -> Wild {
        let mut pieces: Vec<&str> = pattern.split(['*', '?']).collect();
        pieces.retain(|piece| !piece.is_empty());
        pieces.sort_by_key(|piece| std::cmp::Reverse(piece.len()));
        Wild {
            pieces: pieces.into_iter().map(Needle::new).collect(),
            pattern,
        }
    }
}

/// The last few [`PathSet`]s of one segment. A segment's folders never change,
/// so neither do these: the second page, the counts beside it and the next look
/// at the same list read no folder again. A handful of bytes a folder each.
#[derive(Debug, Default)]
pub struct PathCache {
    sets: parking_lot::Mutex<Vec<Kept>>,
    /// Whose each folder is and how deep: three bytes a folder, once asked.
    places: Once<scour_core::Place>,
    depths: Once<u16>,
}

/// Something of every folder, by number.
type Once<T> = parking_lot::Mutex<Option<std::sync::Arc<[T]>>>;

/// A set, by the term asked for and whether with its marks.
type Kept = ((String, bool), std::sync::Arc<PathSet>);

/// Two terms of one query, or one being typed and the one before it.
const PATHS_KEPT: usize = 2;

impl PathCache {
    pub(crate) fn clear(&self) {
        *self.sets.lock() = Vec::new();
        *self.places.lock() = None;
        *self.depths.lock() = None;
    }

    /// Whose each of the segment's folders is, by number.
    pub(super) fn places(seg: &Segment<'_>) -> std::sync::Arc<[scour_core::Place]> {
        once(seg.paths.map(|p| &p.places), || seg.dirs.places())
    }

    /// How deep each of them is.
    pub(super) fn depths(seg: &Segment<'_>) -> std::sync::Arc<[u16]> {
        once(seg.paths.map(|p| &p.depths), || seg.dirs.depths())
    }
}

/// What the segment keeps, read where nobody has yet. Held while it is read: a
/// second query would only read it again.
fn once<T>(kept: Option<&Once<T>>, read: impl FnOnce() -> Vec<T>) -> std::sync::Arc<[T]> {
    let Some(kept) = kept else {
        return read().into();
    };
    std::sync::Arc::clone(kept.lock().get_or_insert_with(|| read().into()))
}

/// Folders worth a second thread, about a millisecond of reading them.
const PARALLEL_DIRS: usize = 32_768;

/// Which directories a path term can be answered from. **A path is a directory,
/// a separator and a name**, so "the path holds `t`" is the directory holding
/// `t`, or `t` straddling the separator. Read once a query: 313,641 directories
/// against 3,019,671 rows.
#[derive(Debug)]
pub struct PathSet {
    /// Directories holding the term anywhere in them.
    pub(super) whole: Vec<bool>,
    /// Directories ending with the part of the term before its last slash.
    pub(super) ending: Vec<bool>,
    /// What a name must start with, for those.
    pub(super) tail: Vec<u8>,
    /// The term again, when it could be in the **name** — which it can be
    /// whenever it holds no separator. `path:rapor` matches `/home/u/x/rapor.pdf`
    /// on the name alone, and a set of directories cannot see that.
    pub(super) in_name: Option<Needle>,
    /// How many directories up to each number can hold a match, for a term with
    /// a separator — where only `whole` and `ending` can answer. A block whose
    /// directory numbers hold none of them is not read: the zone map `under:`
    /// already skips on. Empty when the name could answer instead and nothing
    /// says which blocks' names can.
    reach: Vec<u32>,
    /// The blocks whose names can hold the term, by the trigram index, when the
    /// name could answer: with `reach`, what lets `path:rapor` skip the blocks
    /// neither a directory nor a name can match in. Sorted.
    named: Option<Vec<u32>>,
    /// The term is asked of paths with their marks, so of a name with its own.
    pub(super) marked: bool,
}

impl PathSet {
    /// [`PathSet::build`], or the one the segment kept from the last time.
    pub(super) fn of(
        term: &str,
        plain: &str,
        marked: bool,
        seg: &Segment<'_>,
    ) -> std::sync::Arc<PathSet> {
        let Some(cache) = seg.paths else {
            return std::sync::Arc::new(PathSet::build(term, plain, marked, seg));
        };
        let key = (if marked { term } else { plain }.to_owned(), marked);
        if let Some((_, set)) = cache.sets.lock().iter().find(|(k, _)| *k == key) {
            return std::sync::Arc::clone(set);
        }
        // Built with the cache let go: two at once build it twice, neither waits.
        let set = std::sync::Arc::new(PathSet::build(term, plain, marked, seg));
        let mut kept = cache.sets.lock();
        if kept.len() >= PATHS_KEPT {
            kept.remove(0);
        }
        kept.push((key, std::sync::Arc::clone(&set)));
        set
    }

    /// `term` is as the parser folded it and `plain` the same without marks;
    /// `marked` says which of the two a path is asked for.
    pub(super) fn build(term: &str, plain: &str, marked: bool, seg: &Segment<'_>) -> PathSet {
        let term = if marked { term } else { plain };
        let (head, tail) = match term.rsplit_once('/') {
            Some((head, tail)) => (head, tail),
            // No separator at all: nothing straddles, and `whole` answers it.
            None => (term, ""),
        };
        let count = seg.dirs.len();
        let mut set = PathSet {
            whole: vec![false; count],
            ending: vec![false; count],
            tail: tail.as_bytes().to_vec(),
            in_name: None,
            reach: Vec::new(),
            named: None,
            marked,
        };
        let needle = Needle::new(term);
        set.in_name = (!term.contains('/')).then(|| Needle::new(term));
        let read = |from: usize, whole: &mut [bool], ending: &mut [bool]| {
            let mut fold = Folded::default();
            let mut cased = String::new();
            seg.dirs.each_bytes_in(from..from + whole.len(), |id, dir| {
                // Folded once and asked twice — the fold a name of this segment
                // got, or the one that keeps marks when the term is asked of them.
                let text = (marked && !dir.is_ascii()).then(|| std::str::from_utf8(dir).ok());
                let folded = match text.flatten() {
                    Some(dir) => {
                        cased.clear();
                        DefaultFolder.fold_into(dir, &mut cased);
                        cased.as_bytes()
                    }
                    None => fold.fold_bytes(dir),
                };
                whole[id - from] = needle.found_in(folded);
                ending[id - from] = folded.ends_with(head.as_bytes());
            });
        };
        let threads = search_threads();
        if count < PARALLEL_DIRS || threads <= 1 {
            read(0, &mut set.whole, &mut set.ending);
        } else {
            let per = count.div_ceil(threads);
            std::thread::scope(|scope| {
                let parts = set.whole.chunks_mut(per).zip(set.ending.chunks_mut(per));
                for (i, (whole, ending)) in parts.enumerate() {
                    let read = &read;
                    scope.spawn(move || read(i * per, whole, ending));
                }
            });
        }
        if set.in_name.is_some() && std::env::var_os("SCOUR_NO_TRIGRAM").is_none() {
            set.named = seg.tri.candidates(plain.as_bytes());
        }
        if set.in_name.is_none() || set.named.is_some() {
            set.reach.reserve_exact(count + 1);
            let mut n = 0u32;
            set.reach.push(0);
            for (w, e) in set.whole.iter().zip(&set.ending) {
                n += u32::from(*w || *e);
                set.reach.push(n);
            }
        }
        set
    }

    /// Can `block`, whose directory numbers run from `lo` to `hi`, hold a match?
    pub(super) fn admits(&self, block: usize, lo: u32, hi: u32) -> bool {
        if self.reach.is_empty() {
            return true;
        }
        if let Some(named) = &self.named
            && named.binary_search(&(block as u32)).is_ok()
        {
            return true;
        }
        let at = |i: u32| self.reach.get(i as usize).copied();
        match (at(lo), at(hi.saturating_add(1))) {
            (Some(below), Some(through)) => through > below,
            // A number past the table: say yes rather than guess.
            _ => true,
        }
    }
}

/// What one step away from home costs. Eight, so that sixty steps — the most the
/// table records — stay under the gap between two rungs even after a long name
/// has taken its 255.
pub(super) const STEP: i64 = 8;
