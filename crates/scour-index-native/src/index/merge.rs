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

/// In a kind's place: a row left out, its name's bytes being damaged.
const UNREADABLE: u16 = (1 << KIND_BITS) - 1;
const _: () = assert!(scour_core::Kind::ALL.len() <= UNREADABLE as usize);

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
    /// Empty, and `is_readable` unset, where the bytes are not a name.
    name: String,
    is_readable: bool,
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
            is_readable: false,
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
        let name = self.names.read(&self.rows.seg.names, row);
        self.is_readable = name.is_some();
        self.name.clear();
        self.name.push_str(name.unwrap_or_default());
        true
    }

    /// The row's directory as the result numbers it.
    fn dir_in(&mut self, dirs: &mut DirWriter) -> u32 {
        match self.dirs.get_mut(self.dir as usize) {
            Some(dir) if *dir != NONE => *dir,
            known => {
                let path = self.rows.seg.dirs.get(self.dir).unwrap_or_default();
                let dir = dirs.intern(&path);
                known.into_iter().for_each(|known| *known = dir);
                dir
            }
        }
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
    /// The segment and, in the low bits, the kind of every row in turn; how many
    /// of them the result has.
    from: Vec<u16>,
    rows: u32,
}

impl<'a> Merge<'a> {
    /// `ids` are the segments' own maps, in the same order; [`MOST`] at most.
    pub(super) fn new(segments: &'a [Segment<'a>], ids: Vec<IdMap<'a>>) -> Merge<'a> {
        Merge {
            segments,
            ids,
            placed: Vec::new(),
            from: Vec::new(),
            rows: 0,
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
            let mut kind = UNREADABLE;
            if head.is_readable {
                each(head.dir_in(dirs), &head.name);
                self.placed[head.at][head.row] = self.rows;
                self.rows += 1;
                kind = scour_core::kind_of(head.is_dir, &head.name, head.mode)
                    .as_u8()
                    .into();
            }
            self.from.push((head.at as u16) << KIND_BITS | kind);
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
        crate::ids::merged(&self.ids, &placed, self.rows as usize).unwrap_or_else(|| {
            // A map that is damaged: the digests are made again.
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
            let Some(row) = from.next().filter(|_| kind != UNREADABLE) else {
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
mod tests;
