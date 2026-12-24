//! Turning entries into the files of a segment: one pass to intern directories
//! and collect names, one to write the columns. Rows come out newest-first.

use scour_core::{Entry, Result};

use crate::columns::{ColumnWriter, Field};
use crate::dirs::DirWriter;
use crate::ids::IdWriter;
use crate::names::NameWriter;
use crate::trigram::TrigramWriter;

/// The blobs a segment consists of.
#[derive(Debug, Default, Clone)]
pub struct SegmentBytes {
    /// How each name's spelling differs from its fold. See [`crate::spelling`].
    pub spell: Vec<u8>,
    /// The names, folded once here so no query ever folds them again.
    pub fnames: Vec<u8>,
    pub cols: Vec<u8>,
    pub dirs: Vec<u8>,
    pub ids: Vec<u8>,
    /// Which blocks hold which trigrams: the filter a selective term skips by.
    pub tri_dict: Vec<u8>,
    pub tri_post: Vec<u8>,
    pub alive: Vec<u8>,
    /// The rows in ascending path order, a packed row number each. See
    /// [`crate::order`].
    pub porder: Vec<u8>,
    /// The rows in folded-name order: a packed row number and one tie bit a row.
    pub norder: Vec<u8>,
    /// The rows in folded-extension order, grouped as the name order is and
    /// stored as steps. See [`crate::extension_order`].
    pub eorder: Vec<u8>,
}

impl SegmentBytes {
    pub fn total(&self) -> usize {
        self.spell.len()
            + self.fnames.len()
            + self.cols.len()
            + self.dirs.len()
            + self.ids.len()
            + self.tri_dict.len()
            + self.tri_post.len()
            + self.alive.len()
            + self.porder.len()
            + self.norder.len()
            + self.eorder.len()
    }
}

/// Build a segment from entries, in any order. Rows come out newest first with
/// the path breaking ties, so two runs over one input give identical bytes.
pub fn build(entries: &[Entry]) -> SegmentBytes {
    let mut order: Vec<&Entry> = entries.iter().collect();
    order.sort_unstable_by(|a, b| b.meta.mtime.cmp(&a.meta.mtime).then(a.path.cmp(&b.path)));
    build_sorted(&mut |emit: &mut dyn FnMut(&Entry)| {
        for e in &order {
            emit(e);
        }
    })
}

/// The files of a segment, as [`build_into`] finishes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum File {
    Spell,
    Fnames,
    Cols,
    Dirs,
    Ids,
    TriDict,
    TriPost,
    Alive,
    Porder,
    Norder,
    Eorder,
}

/// Build a segment from entries already in the stored order. `pass` is invoked
/// **twice** and must yield the same entries in the same order both times; out
/// of order corrupts nothing, it costs only the early exit a search assumes.
pub fn build_sorted(pass: &mut dyn FnMut(&mut dyn FnMut(&Entry))) -> SegmentBytes {
    build_in_memory(&mut Entries::new(pass))
}

/// [`build_into`], keeping every file.
pub(crate) fn build_in_memory(from: &mut dyn Rows) -> SegmentBytes {
    let mut out = SegmentBytes::default();
    let built = build_into(from, &mut |file, bytes| {
        *match file {
            File::Spell => &mut out.spell,
            File::Fnames => &mut out.fnames,
            File::Cols => &mut out.cols,
            File::Dirs => &mut out.dirs,
            File::Ids => &mut out.ids,
            File::TriDict => &mut out.tri_dict,
            File::TriPost => &mut out.tri_post,
            File::Alive => &mut out.alive,
            File::Porder => &mut out.porder,
            File::Norder => &mut out.norder,
            File::Eorder => &mut out.eorder,
        } = bytes;
        Ok(())
    });
    debug_assert!(built.is_ok(), "keeping a part cannot fail");
    out
}

/// What a segment is built from: its rows in the stored order, gone over twice.
pub(crate) trait Rows {
    /// Each row's directory, as `dirs` numbers it, and its name.
    fn names(&mut self, dirs: &mut DirWriter, each: &mut dyn FnMut(u32, &str));
    /// The id map of those rows. Asked for once, after the names.
    fn ids(&mut self) -> Vec<u8>;
    /// Each row's numbers, in the same order; the directory's is not used.
    fn numbers(&mut self, each: &mut dyn FnMut([i64; Field::ALL.len()]));
}

/// Entries already in the stored order, as what goes over them all.
pub(crate) struct Entries<'a> {
    pass: &'a mut dyn FnMut(&mut dyn FnMut(&Entry)),
    ids: IdWriter,
}

impl<'a> Entries<'a> {
    pub(crate) fn new(pass: &'a mut dyn FnMut(&mut dyn FnMut(&Entry))) -> Entries<'a> {
        Entries {
            pass,
            ids: IdWriter::new(),
        }
    }
}

impl Rows for Entries<'_> {
    fn names(&mut self, dirs: &mut DirWriter, each: &mut dyn FnMut(u32, &str)) {
        let ids = &mut self.ids;
        (self.pass)(&mut |e: &Entry| {
            ids.push(e.id.source, &e.path, ids.len() as u32);
            each(dirs.intern(e.parent()), e.name());
        });
    }

    fn ids(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.ids).finish()
    }

    fn numbers(&mut self, each: &mut dyn FnMut([i64; Field::ALL.len()])) {
        (self.pass)(&mut |e: &Entry| {
            let mut r = [0i64; Field::ALL.len()];
            r[Field::Size.index()] = e.meta.size;
            r[Field::Mtime.index()] = e.meta.mtime;
            r[Field::Ctime.index()] = e.meta.ctime;
            r[Field::Atime.index()] = e.meta.atime;
            r[Field::Mode.index()] = e.meta.mode;
            r[Field::Uid.index()] = e.meta.uid;
            r[Field::Gid.index()] = e.meta.gid;
            r[Field::Disk.index()] = e.meta.disk;
            r[Field::Items.index()] = e.meta.items;
            r[Field::Kind.index()] = e.kind().as_u8() as i64;
            r[Field::IsDir.index()] = i64::from(e.is_dir);
            r[Field::Source.index()] = e.id.source.0 as i64;
            r[Field::Links.index()] = e.meta.links.max(1);
            each(r);
        });
    }
}

/// Build a segment, handing each file over as soon as it is whole, so a caller
/// that writes them holds one at a time. Every file comes once, `Alive` last; a
/// refusal ends the build. Answers how many rows there were.
pub(crate) fn build_into(
    from: &mut dyn Rows,
    keep: &mut dyn FnMut(File, Vec<u8>) -> Result<()>,
) -> Result<usize> {
    let mut dirs = DirWriter::new();
    let mut names = NameWriter::new();
    let mut tri = TrigramWriter::new();
    let mut dir_of: Vec<u32> = Vec::new();
    from.names(&mut dirs, &mut |dir, name| {
        dir_of.push(dir);
        tri.push_folded(names.push_and_fold(name));
    });
    let rows = dir_of.len();
    keep(File::Ids, from.ids())?;
    let (tri_dict, tri_post) = tri.finish();
    keep(File::TriDict, tri_dict)?;
    keep(File::TriPost, tri_post)?;
    let (dir_bytes, remap) = dirs.finish();
    // `intern` hands out provisional numbers; the table is sorted when written.
    // Remapped in place — the path order below wants the final numbers.
    for id in &mut dir_of {
        *id = remap[*id as usize];
    }
    drop(remap);

    // The path order is built here and nowhere else: the one moment the sorted
    // directory table and every spelled name are both in hand and unpacked.
    let porder = match crate::dirs::DirTable::open(&dir_bytes) {
        Some(table) => crate::order::build(&table, &dir_of, names.spelled()),
        // No order for an unreadable table; a search falls back to building keys.
        None => Vec::new(),
    };
    keep(File::Dirs, dir_bytes)?;
    keep(File::Porder, porder)?;

    // Names are folded once in `NameWriter`, so a query never folds the corpus
    // again. Both name orders come before the columns: the names go with them.
    let (norder, order) = crate::name_order::build_reusing(rows, names.folded(), Vec::new());
    keep(File::Norder, norder)?;
    let eorder = crate::extension_order::build(rows, names.spelled(), names.folded(), order);
    keep(File::Eorder, eorder)?;
    // The block table is prepended in place, so finishing never holds a second
    // copy of the fold.
    let (spell, folded) = names.finish_both();
    keep(File::Spell, spell)?;
    keep(File::Fnames, folded)?;

    let mut cols = ColumnWriter::new();
    let mut row = 0usize;
    from.numbers(&mut |mut values| {
        values[Field::DirId.index()] = i64::from(dir_of[row]);
        row += 1;
        cols.push(values);
    });
    drop(dir_of);
    keep(File::Cols, cols.finish())?;
    // Every row starts alive. A removal clears a bit; nothing is rewritten.
    keep(File::Alive, alive_bits(rows))?;
    Ok(rows)
}

/// A bitmap with exactly `rows` bits set. The last byte is masked: whatever
/// counts live rows would otherwise count the bits past the end too.
fn alive_bits(rows: usize) -> Vec<u8> {
    let mut alive = vec![0xffu8; rows.div_ceil(8)];
    let spare = rows % 8;
    if spare != 0
        && let Some(last) = alive.last_mut()
    {
        *last = (1u8 << spare) - 1;
    }
    alive
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::columns::ColumnBlocks;
    use crate::dirs::DirTable;
    use crate::extension_order::ExtensionOrder;
    use crate::name_order::NameOrder;
    use crate::names::NameArena;
    use crate::order::PathOrder;
    use crate::search::Segment;
    use crate::spelling::Spelling;
    use crate::trigram::TrigramIndex;
    use scour_core::{EntryId, Meta, SourceId};

    fn entry(path: &str, mtime: i64) -> Entry {
        Entry {
            id: EntryId::path_hash(SourceId(0), path),
            path: path.into(),
            is_dir: false,
            meta: Meta {
                mtime,
                size: 100,
                ..Meta::UNKNOWN
            },
        }
    }

    #[test]
    fn rows_come_out_newest_first() {
        let entries = vec![
            entry("/a/old.rs", 100),
            entry("/a/new.rs", 300),
            entry("/a/mid.rs", 200),
        ];
        let b = build(&entries);
        let arena = NameArena::open(&b.fnames).expect("names");
        assert_eq!(arena.get(0), Some("new.rs"));
        assert_eq!(arena.get(1), Some("mid.rs"));
        assert_eq!(arena.get(2), Some("old.rs"));
    }

    #[test]
    fn building_is_reproducible() {
        // Same bytes from either input order, or a merge cannot be checked
        // against a rebuild.
        let mut a = vec![
            entry("/x/b.rs", 5),
            entry("/x/a.rs", 5),
            entry("/y/c.rs", 9),
        ];
        let first = build(&a);
        a.reverse();
        let second = build(&a);
        assert_eq!(first.spell, second.spell);
        assert_eq!(first.fnames, second.fnames);
        assert_eq!(first.cols, second.cols);
        assert_eq!(first.dirs, second.dirs);
    }

    #[test]
    fn a_row_reconstructs_into_the_entry_it_came_from() {
        let entries = vec![entry("/home/u/Projeler/main.rs", 42)];
        let b = build(&entries);
        let seg = Segment {
            names: Spelling::open(NameArena::open(&b.fnames).expect("fnames"), &b.spell)
                .expect("spell"),
            folded: NameArena::open(&b.fnames).expect("fnames"),
            cols: ColumnBlocks::open(&b.cols).expect("cols"),
            dirs: DirTable::open(&b.dirs).expect("dirs"),
            tri: TrigramIndex::open(&b.tri_dict, &b.tri_post).expect("tri"),
            porder: PathOrder::open(&b.porder),
            norder: NameOrder::open(&b.norder),
            eorder: ExtensionOrder::open(&b.eorder),
            alive: &b.alive,
            paths: None,
        };
        let got = seg.entry(0).expect("row 0");
        assert_eq!(got.path, "/home/u/Projeler/main.rs");
        assert_eq!(
            got.id, entries[0].id,
            "identity survives the round trip by being rebuilt from the path"
        );
        assert_eq!(got.meta.mtime, 42);
    }

    #[test]
    fn a_file_at_the_root_gets_a_sane_path() {
        let b = build(&[entry("/lonely.txt", 1)]);
        let seg = Segment {
            names: Spelling::open(NameArena::open(&b.fnames).expect("fnames"), &b.spell)
                .expect("spell"),
            folded: NameArena::open(&b.fnames).expect("fnames"),
            cols: ColumnBlocks::open(&b.cols).expect("cols"),
            dirs: DirTable::open(&b.dirs).expect("dirs"),
            tri: TrigramIndex::open(&b.tri_dict, &b.tri_post).expect("tri"),
            porder: PathOrder::open(&b.porder),
            norder: NameOrder::open(&b.norder),
            eorder: ExtensionOrder::open(&b.eorder),
            alive: &b.alive,
            paths: None,
        };
        assert_eq!(seg.entry(0).expect("row").path, "/lonely.txt");
    }

    #[test]
    fn an_empty_input_produces_readable_empty_files() {
        let b = build(&[]);
        assert!(NameArena::open(&b.fnames).expect("names").is_empty());
        assert!(ColumnBlocks::open(&b.cols).expect("cols").is_empty());
        assert!(DirTable::open(&b.dirs).expect("dirs").is_empty());
        assert!(b.alive.is_empty());
    }
}
