//! The rows of several segments as one's: what a fold builds from.
//!
//! Nothing is made of a row that the segment being built does not ask for. Its
//! path is compared only where two segments hold one date, a directory is
//! interned once a segment, and a row's digest is in the id map it comes from.

use crate::build::Rows;
use crate::columns::{BLOCK, Field};
use crate::dirs::DirWriter;
use crate::ids::{IdMap, IdWriter};
use crate::search::Segment;
use crate::spelling::Reader;

/// No number yet: a directory not interned, a row that is not in the result.
const NONE: u32 = u32::MAX;

/// Segments one merge can tell apart: a row's is noted beside its kind, in two
/// bytes.
pub(super) const MOST: usize = 1 << (16 - KIND_BITS);
const KIND_BITS: u32 = 4;
const _: () = assert!(scour_core::Kind::ALL.len() <= 1 << KIND_BITS);

/// A segment's live rows in order, with some of its columns, decoded a block at
/// a time.
struct Going<'a, const N: usize> {
    seg: &'a Segment<'a>,
    fields: [Field; N],
    values: [[i64; BLOCK]; N],
    /// The block being gone through, and which of its rows are still to come.
    block: usize,
    left: u32,
}

impl<'a, const N: usize> Going<'a, N> {
    fn new(seg: &'a Segment<'a>, fields: [Field; N]) -> Self {
        let mut going = Going {
            seg,
            fields,
            values: [[0; BLOCK]; N],
            block: 0,
            left: 0,
        };
        going.enter();
        going
    }

    fn enter(&mut self) {
        self.left = self.seg.alive_in(self.block);
        if self.left != 0 {
            for (&field, values) in self.fields.iter().zip(&mut self.values) {
                self.seg.cols.decode(field, self.block, values);
            }
        }
    }

    fn next(&mut self) -> Option<usize> {
        while self.left == 0 {
            if (self.block + 1) * BLOCK >= self.seg.rows() {
                return None;
            }
            self.block += 1;
            self.enter();
        }
        let at = self.left.trailing_zeros() as usize;
        self.left &= self.left - 1;
        Some(self.block * BLOCK + at)
    }

    fn values(&self, row: usize) -> [i64; N] {
        std::array::from_fn(|n| self.values[n][row % BLOCK])
    }
}

/// A segment at the row it would put into the result next.
struct Head<'a> {
    /// Which of the segments, in the order given.
    at: usize,
    rows: Going<'a, 4>,
    names: Reader,
    /// Its directories as the result numbers them.
    dirs: Vec<u32>,
    row: usize,
    mtime: i64,
    dir: u32,
    is_dir: bool,
    mode: i64,
    name: String,
}

impl<'a> Head<'a> {
    fn new(at: usize, seg: &'a Segment<'a>) -> Option<Self> {
        let fields = [Field::Mtime, Field::DirId, Field::IsDir, Field::Mode];
        let mut head = Head {
            at,
            rows: Going::new(seg, fields),
            names: Reader::default(),
            dirs: vec![NONE; seg.dirs.len()],
            row: 0,
            mtime: 0,
            dir: 0,
            is_dir: false,
            mode: 0,
            name: String::new(),
        };
        head.advance().then_some(head)
    }

    fn advance(&mut self) -> bool {
        let Some(row) = self.rows.next() else {
            return false;
        };
        let [mtime, dir, is_dir, mode] = self.rows.values(row);
        (self.row, self.mtime, self.dir) = (row, mtime, dir as u32);
        (self.is_dir, self.mode) = (is_dir != 0, mode);
        self.name.clear();
        self.name.push_str(self.names.at(&self.rows.seg.names, row));
        true
    }

    /// Newest first, the path breaking a tie: the order [`crate::build`] makes.
    fn is_before(&self, other: &Head<'_>) -> bool {
        let path = |head: &Head<'_>| (head.rows.seg.path(head.row, &head.name), head.at);
        self.mtime > other.mtime || self.mtime == other.mtime && path(self) < path(other)
    }
}

/// What a fold reads: its segments, and what the first pass finds out for the
/// ones after it.
pub(super) struct Merge<'a> {
    segments: &'a [Segment<'a>],
    ids: Vec<IdMap<'a>>,
    /// Each segment's rows as the result numbers them, until the id map is made.
    placed: Vec<Vec<u32>>,
    /// The segment and, in the low bits, the kind of every row of the result.
    from: Vec<u16>,
}

impl<'a> Merge<'a> {
    /// `ids` are the segments' own maps, in the same order; [`MOST`] at most.
    pub(super) fn new(segments: &'a [Segment<'a>], ids: Vec<IdMap<'a>>) -> Merge<'a> {
        Merge {
            segments,
            ids,
            placed: Vec::new(),
            from: Vec::new(),
        }
    }
}

impl Rows for Merge<'_> {
    fn names(&mut self, dirs: &mut DirWriter, each: &mut dyn FnMut(u32, &str)) {
        self.placed = self
            .segments
            .iter()
            .map(|seg| vec![NONE; seg.rows()])
            .collect();
        // The segments with rows left, the one whose turn it is last.
        let mut heads: Vec<Box<Head<'_>>> = Vec::new();
        for (at, seg) in self.segments.iter().enumerate() {
            if let Some(head) = Head::new(at, seg) {
                let at = heads.partition_point(|other| head.is_before(other));
                heads.insert(at, Box::new(head));
            }
        }
        while let Some(head) = heads.last_mut() {
            let dir = match head.dirs.get_mut(head.dir as usize) {
                Some(dir) if *dir != NONE => *dir,
                known => {
                    let path = head.rows.seg.dirs.get(head.dir).unwrap_or_default();
                    let dir = dirs.intern(&path);
                    known.into_iter().for_each(|known| *known = dir);
                    dir
                }
            };
            each(dir, &head.name);
            self.placed[head.at][head.row] = self.from.len() as u32;
            let kind = scour_core::kind_of(head.is_dir, &head.name, head.mode);
            let from = (head.at as u16) << KIND_BITS;
            self.from.push(from | u16::from(kind.as_u8()));
            if !head.advance() {
                heads.pop();
                continue;
            }
            // Mostly its turn again; else behind every one that now comes first.
            let mut at = heads.len() - 1;
            while at > 0 && heads[at - 1].is_before(&heads[at]) {
                heads.swap(at - 1, at);
                at -= 1;
            }
        }
    }

    fn ids(&mut self) -> Vec<u8> {
        let placed = std::mem::take(&mut self.placed);
        crate::ids::merged(&self.ids, &placed, self.from.len()).unwrap_or_else(|| {
            // A map that lacks a row: the digests are made again.
            let mut ids = IdWriter::new();
            for (seg, placed) in self.segments.iter().zip(&placed) {
                let mut names = Reader::default();
                for (row, &at) in placed.iter().enumerate().filter(|(_, at)| **at != NONE) {
                    let path = seg.path(row, names.at(&seg.names, row));
                    ids.push(seg.source_of(row), &path, at);
                }
            }
            ids.finish()
        })
    }

    fn numbers(&mut self, each: &mut dyn FnMut([i64; Field::ALL.len()])) {
        let all = self.segments.iter().map(|seg| Going::new(seg, Field::ALL));
        let mut going: Vec<_> = all.collect();
        for &from in &self.from {
            let kind = from & ((1 << KIND_BITS) - 1);
            let from = &mut going[usize::from(from >> KIND_BITS)];
            let Some(row) = from.next() else {
                continue;
            };
            let mut values = [0; Field::ALL.len()];
            for (field, value) in Field::ALL.into_iter().zip(from.values(row)) {
                values[field.index()] = value;
            }
            values[Field::Kind.index()] = i64::from(kind);
            values[Field::Links.index()] = values[Field::Links.index()].max(1);
            each(values);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segment::Live;
    use scour_core::{Entry, EntryId, Meta, SourceId};

    /// Three segments with dates in common, two sources, dead rows and names of
    /// every spelling: folded into one, every file is what the entries left in
    /// them would have been built into.
    #[test]
    fn a_fold_builds_what_the_rows_themselves_would_have() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % below
        };
        let names = [
            "rapor.PDF",
            "İzin.txt",
            "a",
            "a-b",
            "a.b",
            "ağaç.rs",
            "Makefile",
            "x.o",
        ];
        let mut lives = Vec::new();
        let mut left: Vec<Entry> = Vec::new();
        for (number, rows) in [(1u64, 900), (2, 70), (3, 33)] {
            let mut entries: Vec<Entry> = (0..rows)
                .map(|i| {
                    let dir = ["/a", "/a-b", "/a/a", "/a.b/c", "", "/a/x/y"][next(6)];
                    let path = format!("{dir}/{}{number}{i}", names[next(names.len())]);
                    let is_dir = next(9) == 0;
                    Entry {
                        id: EntryId::path_hash(SourceId(next(2) as u32), &path),
                        path,
                        is_dir,
                        meta: Meta {
                            mtime: 1_000 + next(40) as i64,
                            size: next(5_000) as i64 - 1,
                            mode: [0o644, 0o755][next(2)],
                            links: next(3) as i64,
                            ..Meta::UNKNOWN
                        },
                    }
                })
                .collect();
            let mut live = Live::from_bytes(number, 0, crate::build(&entries)).expect("live");
            entries.sort_by(|a, b| (b.meta.mtime, &a.path).cmp(&(a.meta.mtime, &b.path)));
            for (row, entry) in entries.into_iter().enumerate() {
                match next(5) {
                    0 => drop(live.kill(row)),
                    _ => left.push(entry),
                }
            }
            lives.push(live);
        }
        left.sort_by(|a, b| (b.meta.mtime, &a.path).cmp(&(a.meta.mtime, &b.path)));
        let want = crate::build_sorted(&mut |emit| left.iter().for_each(&mut *emit));
        let views: Vec<_> = lives
            .iter()
            .map(|live| live.view().expect("view"))
            .collect();
        let ids = || lives.iter().map(|live| live.ids().expect("ids")).collect();
        let got = crate::build::build_in_memory(&mut Merge::new(&views, ids()));
        // And with maps that say nothing, whose digests are made again.
        let blind = vec![IdMap::default(); 3];
        let again = crate::build::build_in_memory(&mut Merge::new(&views, blind));
        for got in [got, again] {
            assert_eq!(got.ids, want.ids);
            assert_eq!(got.dirs, want.dirs);
            assert_eq!(got.cols, want.cols);
            assert_eq!(
                (got.spell, got.fnames),
                (want.spell.clone(), want.fnames.clone())
            );
            assert_eq!(
                (got.porder, got.norder),
                (want.porder.clone(), want.norder.clone())
            );
            assert_eq!(
                (got.eorder, got.alive),
                (want.eorder.clone(), want.alive.clone())
            );
            assert_eq!(
                (got.tri_dict, got.tri_post),
                (want.tri_dict.clone(), want.tri_post.clone())
            );
        }
    }
}
