//! A segment on disk.
//!
//! Written once and never edited, so the files are mapped and read without a
//! lock while writing continues elsewhere. One thing changes: which rows are
//! live — a bit a row, so deleting a million files touches 125 KB.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::durable::{replace_synced, write_synced};
use memmap2::Mmap;
use scour_core::{Entry, Error, Result, SourceId};

use crate::build::{File, SegmentBytes};
use crate::columns::ColumnBlocks;
use crate::dirs::DirTable;
use crate::extension_names::ExtensionNames;
use crate::extension_order::ExtensionOrder;
use crate::ids::IdMap;
use crate::name_order::NameOrder;
use crate::names::NameArena;
use crate::order::PathOrder;
use crate::search::Segment;
use crate::spelling::Spelling;
use crate::trigram::TrigramIndex;

/// The pieces a segment is made of, and the extension each is stored under.
const PARTS: [&str; 7] = ["spell", "cols", "dirs", "ids", "tgrams", "tpost", "fnames"];

/// The persisted row orders a segment may be without. Absent means older, not
/// damaged: a search without one builds keys instead, so an old index is not
/// rescanned. Present and the wrong length is refused at [`Live::assemble`].
const PORDER: &str = "porder";
const NORDER: &str = "norder";
const EORDER: &str = "eorder";

fn part_path(dir: &Path, number: u64, ext: &str) -> PathBuf {
    dir.join(format!("seg-{number:08}.{ext}"))
}

/// One piece of a segment: mapped from a file, or held in memory. The second
/// case lets a change be searchable before it is durable — a segment write and
/// sync is 22.5 ms whatever it carries. Every reader takes a `&[u8]` either way.
#[derive(Debug, Clone)]
enum Part {
    Mapped(Arc<Mmap>),
    Owned(Arc<Vec<u8>>),
}

impl Part {
    fn mapped(m: Mmap) -> Part {
        Part::Mapped(Arc::new(m))
    }

    fn owned(v: Vec<u8>) -> Part {
        Part::Owned(Arc::new(v))
    }

    /// Hand its mapped pages back to the kernel's cache: the process stops
    /// counting them, and the next read maps them again at a minor fault.
    fn let_go(&self) {
        let Part::Mapped(m) = self else { return };
        // SAFETY: a shared, read-only mapping of a file nobody rewrites (see
        // `Live::open`): dropped pages come back with the same bytes, so a
        // reader holding a slice sees nothing change.
        #[cfg(unix)]
        let _ = unsafe { m.unchecked_advise(memmap2::UncheckedAdvice::DontNeed) };
        // Windows has no DONTNEED for a view. Unlocking a range that was never
        // locked takes its pages out of the working set, which is the same: a
        // clean file page leaves, and a later read faults it back from the file.
        #[cfg(windows)]
        if !m.is_empty() {
            // SAFETY: the range is this mapping's own; unlocking changes
            // residency only, never the bytes.
            unsafe {
                windows_sys::Win32::System::Memory::VirtualUnlock(m.as_ptr().cast(), m.len());
            }
        }
    }
}

impl std::ops::Deref for Part {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Part::Mapped(m) => m,
            Part::Owned(v) => v,
        }
    }
}

/// An opened segment: immutable mapped parts and one mutable bitmap. **A clone
/// is a snapshot**: the parts are shared, and the bitmap is copied by whichever
/// side kills a row first, so taking one costs a few counters.
#[derive(Debug, Clone)]
pub struct Live {
    pub number: u64,
    /// The reconciliation pass this segment was written during. Per segment,
    /// not per row: a flush begins each generation, so no segment spans two.
    pub generation: u64,
    maps: Vec<Part>,
    /// The rows in path order, for a segment written since [`PORDER`] existed.
    porder: Option<Part>,
    /// The rows in folded-name order, for a segment written since [`NORDER`]
    /// existed.
    norder: Option<Part>,
    /// The rows in folded-extension order, for a segment written since
    /// [`EORDER`] existed.
    eorder: Option<Part>,
    alive: Arc<Vec<u8>>,
    rows: usize,
    /// How many of those rows are directories, counted once at open: `stats()`
    /// runs once a second and this walks a column of every row. The total, not
    /// the live count — it drifts by the number of folders deleted since.
    dirs: usize,
    /// How many rows this segment has lost since it was opened: a stamp, not a
    /// statistic. Anything derived from live rows is valid only while this is
    /// unchanged, in `O(1)`. Zero at open, as a derived table is too.
    deaths: u64,
    paths: Arc<crate::search::PathCache>,
    extensions: Arc<OnceLock<ExtensionNames>>,
}

/// Why a part the manifest names could not be read. One that is not there is a
/// damaged index, which is built again, not a service that never starts.
fn lost(e: &std::io::Error, path: &Path) -> Error {
    match e.kind() {
        std::io::ErrorKind::NotFound => Error::IndexCorrupt {
            detail: format!("{} is missing", path.display()),
        },
        _ => Error::io(e, &path.to_string_lossy()),
    }
}

impl Live {
    /// Write a segment and open it.
    pub fn write(dir: &Path, number: u64, generation: u64, bytes: &SegmentBytes) -> Result<Live> {
        let blobs = [
            &bytes.spell,
            &bytes.cols,
            &bytes.dirs,
            &bytes.ids,
            &bytes.tri_dict,
            &bytes.tri_post,
            &bytes.fnames,
        ];
        // A number is written once, so anything already under it was left by a
        // crash: a published segment is numbered before the manifest records the
        // next number, and the index reopened hands it out again. Overwriting is
        // not enough — an order file this segment does not have would be read as
        // its own.
        Live::erase(dir, number);
        let written = (|| -> Result<()> {
            // Synced: a manifest surviving a crash its segments did not is an
            // index that cannot be opened.
            for (ext, blob) in PARTS.iter().zip(blobs) {
                write_synced(&part_path(dir, number, ext), blob)?;
            }
            // Written only when there is one: absent is a meaningful state, and
            // an empty blob is what an unreadable directory table produces.
            if !bytes.porder.is_empty() {
                write_synced(&part_path(dir, number, PORDER), &bytes.porder)?;
            }
            if !bytes.norder.is_empty() {
                write_synced(&part_path(dir, number, NORDER), &bytes.norder)?;
            }
            if !bytes.eorder.is_empty() {
                write_synced(&part_path(dir, number, EORDER), &bytes.eorder)?;
            }
            write_synced(&part_path(dir, number, "alive"), &bytes.alive)?;
            Ok(())
        })();
        if let Err(e) = written {
            // A full disk is the usual reason, and what was written of this
            // segment is the first thing to give back: the rows are retried
            // under another number, and nothing names this one.
            Live::erase(dir, number);
            return Err(e);
        }
        Live::open(dir, number, generation)
    }

    /// Build a segment onto the disk a file at a time and open it: a rebuild of
    /// everything held the whole of it in memory before the first was written.
    /// `None` when there were no rows, and then nothing is left behind.
    pub(crate) fn build(
        dir: &Path,
        number: u64,
        generation: u64,
        from: &mut dyn crate::build::Rows,
    ) -> Result<Option<Live>> {
        // As in [`Live::write`], both.
        Live::erase(dir, number);
        let rows = crate::build::build_into(from, &mut |file, bytes| {
            let ext = match file {
                File::Spell => PARTS[0],
                File::Cols => PARTS[1],
                File::Dirs => PARTS[2],
                File::Ids => PARTS[3],
                File::TriDict => PARTS[4],
                File::TriPost => PARTS[5],
                File::Fnames => PARTS[6],
                File::Porder => PORDER,
                File::Norder => NORDER,
                File::Eorder => EORDER,
                File::Alive => "alive",
            };
            let optional = matches!(file, File::Porder | File::Norder | File::Eorder);
            if optional && bytes.is_empty() {
                return Ok(());
            }
            write_synced(&part_path(dir, number, ext), &bytes)
        });
        match rows {
            Ok(rows) if rows > 0 => Live::open(dir, number, generation).map(Some),
            Ok(_) => {
                Live::erase(dir, number);
                Ok(None)
            }
            Err(e) => {
                Live::erase(dir, number);
                Err(e)
            }
        }
    }

    pub fn open(dir: &Path, number: u64, generation: u64) -> Result<Live> {
        let mut maps = Vec::with_capacity(PARTS.len());
        for ext in PARTS {
            let p = part_path(dir, number, ext);
            let f = std::fs::File::open(&p).map_err(|e| lost(&e, &p))?;
            // SAFETY: a segment is written once and then only deleted, so no
            // one rewrites the file underneath the mapping.
            let m = unsafe { Mmap::map(&f) }.map_err(|e| Error::io(&e, &p.to_string_lossy()))?;
            maps.push(Part::mapped(m));
        }
        // Missing is allowed here and nowhere else (see [`PORDER`]), and only
        // `NotFound` means older — any other error is reported.
        let p = part_path(dir, number, PORDER);
        let porder = match std::fs::File::open(&p) {
            Ok(f) => Some(Part::mapped(
                unsafe { Mmap::map(&f) }.map_err(|e| Error::io(&e, &p.to_string_lossy()))?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::io(&e, &p.to_string_lossy())),
        };
        let p = part_path(dir, number, NORDER);
        let norder = match std::fs::File::open(&p) {
            Ok(f) => Some(Part::mapped(
                unsafe { Mmap::map(&f) }.map_err(|e| Error::io(&e, &p.to_string_lossy()))?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::io(&e, &p.to_string_lossy())),
        };
        let p = part_path(dir, number, EORDER);
        let eorder = match std::fs::File::open(&p) {
            Ok(f) => Some(Part::mapped(
                unsafe { Mmap::map(&f) }.map_err(|e| Error::io(&e, &p.to_string_lossy()))?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::io(&e, &p.to_string_lossy())),
        };
        let p = part_path(dir, number, "alive");
        let alive = std::fs::read(&p).map_err(|e| lost(&e, &p))?;
        Live::assemble(number, generation, maps, porder, norder, eorder, alive)
    }

    /// A segment that was never written, and may never be: the bytes `write`
    /// would have stored, kept in memory. A real segment to every reader; the
    /// only thing it is not is durable.
    pub fn in_memory(number: u64, generation: u64, bytes: &SegmentBytes) -> Result<Live> {
        let maps = vec![
            Part::owned(bytes.spell.clone()),
            Part::owned(bytes.cols.clone()),
            Part::owned(bytes.dirs.clone()),
            Part::owned(bytes.ids.clone()),
            Part::owned(bytes.tri_dict.clone()),
            Part::owned(bytes.tri_post.clone()),
            Part::owned(bytes.fnames.clone()),
        ];
        let porder = (!bytes.porder.is_empty()).then(|| Part::owned(bytes.porder.clone()));
        let norder = (!bytes.norder.is_empty()).then(|| Part::owned(bytes.norder.clone()));
        let eorder = (!bytes.eorder.is_empty()).then(|| Part::owned(bytes.eorder.clone()));
        Live::assemble(
            number,
            generation,
            maps,
            porder,
            norder,
            eorder,
            bytes.alive.clone(),
        )
    }

    /// [`Live::in_memory`] taking the bytes rather than copying them: what a
    /// publish does once a second with a segment that exists nowhere else.
    pub fn from_bytes(number: u64, generation: u64, bytes: SegmentBytes) -> Result<Live> {
        let SegmentBytes {
            spell,
            fnames,
            cols,
            dirs,
            ids,
            tri_dict,
            tri_post,
            alive,
            porder,
            norder,
            eorder,
        } = bytes;
        let maps = [spell, cols, dirs, ids, tri_dict, tri_post, fnames]
            .into_iter()
            .map(Part::owned)
            .collect();
        let owned = |v: Vec<u8>| (!v.is_empty()).then_some(Part::owned(v));
        Live::assemble(
            number,
            generation,
            maps,
            owned(porder),
            owned(norder),
            owned(eorder),
            alive,
        )
    }

    /// Everything [`Live::write`] needs to put this segment on disk, copied: for
    /// one that has only been in memory. The live bits are as they are now.
    pub fn bytes(&self) -> SegmentBytes {
        let part = |i: usize| self.maps[i].to_vec();
        let order = |p: &Option<Part>| p.as_deref().map(<[u8]>::to_vec).unwrap_or_default();
        SegmentBytes {
            spell: part(0),
            cols: part(1),
            dirs: part(2),
            ids: part(3),
            tri_dict: part(4),
            tri_post: part(5),
            fnames: part(6),
            alive: self.alive.to_vec(),
            porder: order(&self.porder),
            norder: order(&self.norder),
            eorder: order(&self.eorder),
        }
    }

    /// Let go of every mapped page. A walk that recognised four million
    /// unchanged rows left 162 MB of the index resident that no query of the
    /// day came back for.
    pub fn release_pages(&self) {
        self.paths.clear();
        let orders = [&self.porder, &self.norder, &self.eorder];
        for part in self.maps.iter().chain(orders.into_iter().flatten()) {
            part.let_go();
        }
    }

    /// The same for the path digests: 51 MB for ten million rows, read end to
    /// end for the folder rows' table and then by no question at all.
    pub(crate) fn release_ids(&self) {
        self.maps[3].let_go();
    }

    /// The names of the extension order's groups, read at the first count that
    /// wants them. The arena's pages go again with that: a name here and one
    /// there had mapped most of it.
    pub(crate) fn extension_names(
        &self,
        seg: &Segment<'_>,
        order: &ExtensionOrder<'_>,
    ) -> &ExtensionNames {
        self.extensions.get_or_init(|| {
            let names = ExtensionNames::read(seg, order);
            self.maps[6].let_go();
            names
        })
    }

    /// Take on another copy's live bits and its death count: the same segment,
    /// written down while rows kept dying in the copy that was being read.
    pub fn adopt_alive(&mut self, from: &Live) {
        debug_assert_eq!(self.rows, from.rows, "one segment, two copies");
        self.alive = Arc::clone(&from.alive);
        self.dirs = from.dirs;
        self.deaths = from.deaths;
    }

    /// Record every distinct [`SourceId`] present in this segment's column block headers.
    pub fn collect_sources(&self, out: &mut Vec<SourceId>) {
        let Some(cols) = ColumnBlocks::open(&self.maps[1]) else {
            return;
        };
        for block in 0..self.rows.div_ceil(crate::columns::BLOCK) {
            let Some((lo, hi)) = cols.block_range(crate::columns::Field::Source, block) else {
                continue;
            };
            if lo == hi && lo >= 0 {
                let s = SourceId(lo as u32);
                if !out.contains(&s) {
                    out.push(s);
                }
                continue;
            }
            let from = block * crate::columns::BLOCK;
            let to = (from + crate::columns::BLOCK).min(self.rows);
            for r in from..to {
                if let Some(v) = cols.get(crate::columns::Field::Source, r)
                    && v >= 0
                {
                    let s = SourceId(v as u32);
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
    }

    /// Recompute [`crate::columns::Field::Kind`] from each row's stored name,
    /// directory flag and mode, replacing `.cols` atomically for format 13 → 14.
    pub fn reclassify_kinds(dir: &Path, number: u64, generation: u64) -> Result<()> {
        let seg = Live::open(dir, number, generation)?;
        let new_cols = {
            let view = seg.view()?;
            let mut reader = crate::spelling::Reader::default();
            crate::columns::replace_column(&seg.maps[1], crate::columns::Field::Kind, |row| {
                if view.num_of(crate::columns::Field::IsDir, row) != 0 {
                    return scour_core::Kind::Dir.as_u8() as i64;
                }
                let mode = view.num_of(crate::columns::Field::Mode, row);
                let name = reader.read(&view.names, row).unwrap_or("");
                scour_core::kind_of(false, name, mode).as_u8() as i64
            })
        }
        .ok_or_else(|| Error::IndexCorrupt {
            detail: format!("seg-{number:08}.cols is unreadable"),
        })?;
        drop(seg);
        replace_synced(&part_path(dir, number, "cols"), &new_cols)
    }

    /// Check the pieces agree with each other and count what a search needs.
    /// Shared by both ways in, so an in-memory segment is validated as hard as
    /// one read off a disk.
    fn assemble(
        number: u64,
        generation: u64,
        maps: Vec<Part>,
        porder: Option<Part>,
        norder: Option<Part>,
        eorder: Option<Part>,
        alive: Vec<u8>,
    ) -> Result<Live> {
        let folded = NameArena::open(&maps[6]).ok_or_else(|| Error::IndexCorrupt {
            detail: format!("seg-{number:08}.fnames is unreadable"),
        })?;
        let rows = folded.rows();
        // A short bitmap is not "these rows are dead": it is one bit a row,
        // written whole, so a length saying otherwise is damage.
        let want = rows.div_ceil(8);
        if alive.len() != want {
            return Err(Error::IndexCorrupt {
                detail: format!(
                    "seg-{number:08}.alive is {} bytes for {rows} rows, expected {want}",
                    alive.len()
                ),
            });
        }
        // Nothing is checksummed, so what can be asked cheaply is asked: that
        // the files every row is read from end where their own headers say,
        // for as many rows as the names hold. A file cut short otherwise
        // answers with empty names and zeroes, and orders rows by them.
        let whole = |what: &str, ok: bool| {
            if ok {
                Ok(())
            } else {
                Err(Error::IndexCorrupt {
                    detail: format!("seg-{number:08}.{what} is cut short or not for {rows} rows"),
                })
            }
        };
        whole("fnames", folded.is_whole())?;
        whole(
            "spell",
            Spelling::open(folded, &maps[0]).is_some_and(|s| s.is_whole()),
        )?;
        whole(
            "dirs",
            crate::dirs::DirTable::open(&maps[2]).is_some_and(|d| {
                d.len()
                    .checked_sub(1)
                    .is_none_or(|last| d.get(last as u32).is_some())
            }),
        )?;
        whole(
            "ids",
            IdMap::open(&maps[3]).is_some_and(|ids| ids.len() == rows),
        )?;
        whole(
            "cols",
            ColumnBlocks::open(&maps[1]).is_some_and(|c| c.rows() == rows && c.is_whole()),
        )?;
        // A path order of the wrong length is damage, refused on the bitmap's
        // argument. Contents are not checked further — nothing here is
        // checksummed — but a bad entry cannot be read as a row: see
        // [`PathOrder::at`].
        if let Some(p) = &porder {
            match PathOrder::open(p) {
                Some(o) if o.rows() == rows => {}
                found => {
                    return Err(Error::IndexCorrupt {
                        detail: format!(
                            "seg-{number:08}.{PORDER} holds {} rows, expected {rows}",
                            found.map_or_else(
                                || "an unreadable number of".to_owned(),
                                |o| o.rows().to_string()
                            )
                        ),
                    });
                }
            }
        }
        // Missing is a legacy segment and uses the keyed name walk. Present
        // but short is damage: streaming it would silently omit rows.
        if let Some(p) = &norder {
            match NameOrder::open(p) {
                Some(o) if o.rows() == rows => {}
                found => {
                    return Err(Error::IndexCorrupt {
                        detail: format!(
                            "seg-{number:08}.{NORDER} holds {} rows, expected {rows}",
                            found.map_or_else(
                                || "an unreadable number of".to_owned(),
                                |o| o.rows().to_string()
                            )
                        ),
                    });
                }
            }
        }
        // Extension order has the same optional-versus-damaged contract. A
        // mixed index streams current segments and keys legacy ones.
        if let Some(p) = &eorder {
            match ExtensionOrder::open(p) {
                Some(o) if o.rows() == rows => {}
                found => {
                    return Err(Error::IndexCorrupt {
                        detail: format!(
                            "seg-{number:08}.{EORDER} holds {} rows, expected {rows}",
                            found.map_or_else(
                                || "an unreadable number of".to_owned(),
                                |o| o.rows().to_string()
                            )
                        ),
                    });
                }
            }
        }
        let dirs = ColumnBlocks::open(&maps[1])
            .map(|cols| {
                let mut count = 0usize;
                for block in 0..rows.div_ceil(crate::columns::BLOCK) {
                    if let Some((_, hi)) = cols.block_range(crate::columns::Field::IsDir, block)
                        && hi == 0
                    {
                        continue;
                    }
                    let from = block * crate::columns::BLOCK;
                    let to = (from + crate::columns::BLOCK).min(rows);
                    for r in from..to {
                        let live = alive.get(r / 8).is_some_and(|b| b & (1 << (r % 8)) != 0);
                        if live && cols.get(crate::columns::Field::IsDir, r).unwrap_or(0) != 0 {
                            count += 1;
                        }
                    }
                }
                count
            })
            .unwrap_or(0);
        Ok(Live {
            number,
            generation,
            maps,
            porder,
            norder,
            eorder,
            alive: Arc::new(alive),
            rows,
            dirs,
            deaths: 0,
            paths: Arc::default(),
            extensions: Arc::default(),
        })
    }

    /// Erase a segment's files, and say whether none is left: Windows refuses to
    /// remove a file that a reader's snapshot still has mapped.
    pub fn erase(dir: &Path, number: u64) -> bool {
        let mut gone = true;
        for ext in PARTS
            .iter()
            .chain(std::iter::once(&PORDER))
            .chain(std::iter::once(&NORDER))
            .chain(std::iter::once(&EORDER))
            .chain(std::iter::once(&"alive"))
        {
            // A missing file is the desired state.
            gone &= match std::fs::remove_file(part_path(dir, number, ext)) {
                Ok(()) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            };
        }
        gone
    }

    /// Which of these entries this segment already holds, exactly as they are —
    /// what a rescan asks two million times. Two strategies as in
    /// [`Live::kill_paths`]: a merge for a bulk pass, probes for a watcher's
    /// handful. `keys` must be sorted by [`IdMap::key_of`], each `.1` indexing
    /// `staged`. A row this segment claims sets `decided` whether it matches or
    /// not, so an older segment cannot answer for it; matches reach `out`.
    pub fn spare_paths(
        &self,
        keys: &[(u32, u32)],
        staged: &[Entry],
        decided: &mut [bool],
        out: &mut Vec<(u32, usize)>,
    ) -> Result<()> {
        if keys.is_empty() || self.rows == 0 {
            return Ok(());
        }
        let ids = self.ids()?;
        if ids.is_empty() {
            return Ok(());
        }
        // Rows to confirm, with the entry each one might belong to.
        let mut pairs: Vec<(usize, u32)> = Vec::new();
        if keys.len().saturating_mul(ids.len().ilog2().max(1) as usize) < ids.len() {
            for &(key, at) in keys {
                if decided[at as usize] {
                    continue;
                }
                for row in ids.rows_for(key) {
                    pairs.push((row as usize, at));
                }
            }
        } else {
            ids.join(
                keys.len(),
                |j| keys[j].0,
                |row, j| {
                    if !decided[keys[j].1 as usize] {
                        pairs.push((row as usize, keys[j].1));
                    }
                },
            );
        }
        if pairs.is_empty() {
            return Ok(());
        }
        let seg = self.view()?;
        let mut dirs = std::collections::HashMap::new();
        // In row order, so each name is read on from the one before it.
        pairs.sort_unstable();
        let mut names = crate::spelling::Reader::default();
        for (row, at) in pairs {
            let e = &staged[at as usize];
            // A digest collision can name the same row twice in one pass, and
            // an entry settled by an earlier candidate is not asked again.
            if decided[at as usize] || !self.is_alive(row) {
                continue;
            }
            if !seg.is_at_reading(&mut dirs, Some(&mut names), row, e.id.source, &e.path) {
                continue;
            }
            decided[at as usize] = true;
            // An entry whose `stat` failed says only that the name is there.
            if seg.same_meta(row, &e.meta, e.is_dir)
                || (e.meta == scour_core::Meta::UNKNOWN && seg.is_dir(row) == e.is_dir)
            {
                out.push((at, row));
            }
        }
        Ok(())
    }

    /// The searchable view.
    pub fn view(&self) -> Result<Segment<'_>> {
        let corrupt = |what: &str| Error::IndexCorrupt {
            detail: format!("seg-{:08}.{what} is unreadable", self.number),
        };
        let folded = NameArena::open(&self.maps[6]).ok_or_else(|| corrupt("fnames"))?;
        Ok(Segment {
            names: Spelling::open(folded, &self.maps[0]).ok_or_else(|| corrupt("spell"))?,
            cols: ColumnBlocks::open(&self.maps[1]).ok_or_else(|| corrupt("cols"))?,
            dirs: DirTable::open(&self.maps[2]).ok_or_else(|| corrupt("dirs"))?,
            tri: TrigramIndex::open(&self.maps[4], &self.maps[5])
                .ok_or_else(|| corrupt("tgrams"))?,
            folded,
            // Validated once when the segment was opened, so this cannot fail
            // in a way `assemble` would not already have refused.
            porder: self.porder.as_deref().and_then(PathOrder::open),
            norder: self.norder.as_deref().and_then(NameOrder::open),
            eorder: self.eorder.as_deref().and_then(ExtensionOrder::open),
            alive: &self.alive,
            paths: Some(&self.paths),
        })
    }

    pub fn ids(&self) -> Result<IdMap<'_>> {
        IdMap::open(&self.maps[3]).ok_or_else(|| Error::IndexCorrupt {
            detail: format!("seg-{:08}.ids is unreadable", self.number),
        })
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Directories among them, counted when the segment was opened.
    pub fn dirs(&self) -> usize {
        self.dirs
    }

    pub fn live_rows(&self) -> u64 {
        self.alive.iter().map(|b| b.count_ones() as u64).sum()
    }

    pub fn dead_rows(&self) -> u64 {
        self.rows as u64 - self.live_rows()
    }

    pub fn is_alive(&self, row: usize) -> bool {
        match self.alive.get(row / 8) {
            Some(b) => b & (1 << (row % 8)) != 0,
            None => false,
        }
    }

    /// Clear a row's live bit. Returns whether it was live before.
    pub fn kill(&mut self, row: usize) -> bool {
        if row >= self.rows {
            return false;
        }
        let was = self.is_alive(row);
        if !was {
            return false;
        }
        Arc::make_mut(&mut self.alive)[row / 8] &= !(1 << (row % 8));
        if ColumnBlocks::open(&self.maps[1])
            .and_then(|cols| cols.get(crate::columns::Field::IsDir, row))
            .unwrap_or(0)
            != 0
        {
            self.dirs = self.dirs.saturating_sub(1);
        }
        // Every route to a dead row comes through here, so one counter covers
        // `kill_paths`, the sweep and a commit that replaces a row.
        self.deaths += 1;
        true
    }

    /// How many rows have been retired since this segment was opened.
    pub fn deaths(&self) -> u64 {
        self.deaths
    }

    /// The row holding this path, if the segment has it and it is live. The id
    /// table's candidates are confirmed against the row's directory and name,
    /// so a digest collision costs a comparison and never a wrong answer.
    pub fn find(&self, source: SourceId, path: &str) -> Result<Option<usize>> {
        // The identity table first, the view only if there is something to
        // confirm: almost every probe finds nothing, and opening the view
        // parses four headers.
        let mut dirs = std::collections::HashMap::new();
        let rows: Vec<usize> = self
            .ids()?
            .candidates(source, path)
            .map(|r| r as usize)
            .filter(|&r| self.is_alive(r))
            .collect();
        if rows.is_empty() {
            return Ok(None);
        }
        let seg = self.view()?;
        Ok(rows
            .into_iter()
            .find(|&row| seg.is_at(&mut dirs, row, source, path)))
    }

    /// Kill the rows holding any of these paths, `wanted` sorted by
    /// [`IdMap::key_of`]. Returns how many died. Two strategies: a merge is
    /// `O(rows)` however few paths are wanted — 44 to 74 ms of held write lock
    /// for a watcher's three — so below `wanted × log rows < rows` it is a
    /// binary search each, which is what the table is sorted for.
    pub fn kill_paths(&mut self, wanted: &[(u32, SourceId, &str)]) -> Result<u64> {
        if wanted.is_empty() || self.rows == 0 {
            return Ok(0);
        }
        let victims: Vec<usize> = {
            let ids = self.ids()?;
            let mut pairs: Vec<(usize, usize)> = Vec::new();
            // `ids.len().ilog2()` is one probe, so this is where probing every
            // path stops being cheaper than walking the table.
            if !ids.is_empty()
                && wanted
                    .len()
                    .saturating_mul(ids.len().ilog2().max(1) as usize)
                    < ids.len()
            {
                for (w, (key, _, _)) in wanted.iter().enumerate() {
                    for row in ids.rows_for(*key) {
                        pairs.push((row as usize, w));
                    }
                }
                let seg = if pairs.is_empty() {
                    None
                } else {
                    Some(self.view()?)
                };
                let victims: Vec<usize> = match seg {
                    None => Vec::new(),
                    Some(seg) => {
                        let mut dirs = std::collections::HashMap::new();
                        pairs
                            .into_iter()
                            .filter(|&(row, w)| {
                                self.is_alive(row)
                                    && seg.is_at(&mut dirs, row, wanted[w].1, wanted[w].2)
                            })
                            .map(|(row, _)| row)
                            .collect()
                    }
                };
                let mut gone = 0;
                for row in victims {
                    if self.kill(row) {
                        gone += 1;
                    }
                }
                return Ok(gone);
            }
            ids.join(
                wanted.len(),
                |j| wanted[j].0,
                |row, j| pairs.push((row as usize, j)),
            );
            if pairs.is_empty() {
                Vec::new()
            } else {
                // Only now is the segment opened, and only to confirm that the
                // half-digest was not a collision.
                let seg = self.view()?;
                let mut dirs = std::collections::HashMap::new();
                pairs
                    .into_iter()
                    .filter(|&(row, w)| {
                        self.is_alive(row) && seg.is_at(&mut dirs, row, wanted[w].1, wanted[w].2)
                    })
                    .map(|(row, _)| row)
                    .collect()
            }
        };
        let mut gone = 0;
        for row in victims {
            if self.kill(row) {
                gone += 1;
            }
        }
        Ok(gone)
    }

    /// Every live entry, in stored order. Used by a merge.
    pub fn entries(&self) -> Result<impl Iterator<Item = Entry> + '_> {
        let seg = self.view()?;
        Ok((0..self.rows).filter_map(move |row| {
            if self.is_alive(row) {
                seg.entry(row)
            } else {
                None
            }
        }))
    }

    /// A copy of the live bits, to be written once the lock is released. 262 KB
    /// at two million rows against a 13 ms `fsync` a segment, several a commit.
    pub fn alive_snapshot(&self) -> (u64, Vec<u8>) {
        (self.number, self.alive.to_vec())
    }

    /// Write bits taken by [`Live::alive_snapshot`], with no lock held. A crash
    /// in between leaves the older bitmap, so removed rows come back until the
    /// next sweep — the same as a crash before the write.
    pub fn write_alive(dir: &Path, number: u64, bits: &[u8]) -> Result<()> {
        replace_synced(&part_path(dir, number, "alive"), bits)
    }

    pub fn save_alive(&self, dir: &Path) -> Result<()> {
        // Replaced, not overwritten: read whole at open, so a half-written one
        // makes every row a coin flip between alive and dead.
        replace_synced(&part_path(dir, self.number, "alive"), &self.alive)
    }
}

#[cfg(test)]
mod memory_segment {
    use super::*;
    use scour_core::{EntryId, Meta, SourceId};

    fn entry(path: &str) -> Entry {
        Entry {
            id: EntryId::path_hash(SourceId(0), path),
            path: path.into(),
            is_dir: false,
            meta: Meta::UNKNOWN,
        }
    }

    /// Both ways in must reach the same *reader* — same rows, names and
    /// directory table — or a search answers differently before a commit.
    #[test]
    fn an_unwritten_segment_reads_the_same_as_a_written_one() {
        let rows = [
            entry("/a/one.txt"),
            entry("/a/two.txt"),
            entry("/b/three.txt"),
        ];
        let bytes = crate::build::build(&rows);

        let dir = tempfile::tempdir().expect("tempdir");
        let on_disk = Live::write(dir.path(), 1, 0, &bytes).expect("write");
        let in_ram = Live::in_memory(1, 0, &bytes).expect("in_memory");

        assert_eq!(in_ram.rows(), on_disk.rows());
        assert_eq!(in_ram.live_rows(), on_disk.live_rows());

        let a = on_disk.view().expect("view");
        let b = in_ram.view().expect("view");
        let mut seen = Vec::new();
        for r in 0..on_disk.rows() {
            assert_eq!(b.dir_id(r), a.dir_id(r), "row {r}");
            seen.push(b.path(r, "x"));
            assert_eq!(b.path(r, "x"), a.path(r, "x"), "row {r}");
        }
        seen.sort();
        assert_eq!(
            seen,
            ["/a/x", "/a/x", "/b/x"],
            "the directory table came through"
        );
    }

    /// The validation is shared, so damage is caught on both paths.
    #[test]
    fn an_unwritten_segment_with_a_short_bitmap_is_refused() {
        let rows = [entry("/a/one.txt"), entry("/a/two.txt")];
        let mut bytes = crate::build::build(&rows);
        bytes.alive.clear();
        assert!(
            Live::in_memory(2, 0, &bytes).is_err(),
            "a bitmap that does not cover the rows is damage, not a dead segment"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::build;
    use scour_core::{EntryId, Meta};

    fn entry(path: &str, mtime: i64, _ino: u64) -> Entry {
        Entry {
            id: EntryId::path_hash(SourceId(0), path),
            path: path.into(),
            is_dir: false,
            meta: Meta {
                mtime,
                size: 10,
                ..Meta::UNKNOWN
            },
        }
    }

    #[test]
    fn a_segment_survives_being_written_and_reopened() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let entries = vec![
            entry("/a/one.rs", 300, 1),
            entry("/a/two.rs", 200, 2),
            entry("/b/three.rs", 100, 3),
        ];
        let seg = Live::write(tmp.path(), 1, 7, &build(&entries)).expect("write");
        assert_eq!(seg.rows(), 3);
        assert_eq!(seg.generation, 7);
        drop(seg);

        let seg = Live::open(tmp.path(), 1, 7).expect("reopen");
        assert_eq!(
            seg.view().expect("view").entry(0).expect("row").path,
            "/a/one.rs"
        );
        assert_eq!(seg.live_rows(), 3);
    }

    #[test]
    fn an_entry_is_found_by_its_path_and_not_by_luck() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let entries: Vec<Entry> = (0..500)
            .map(|i| entry(&format!("/a/f{i}.rs"), 1000 - i, i as u64))
            .collect();
        let seg = Live::write(tmp.path(), 1, 0, &build(&entries)).expect("write");
        for e in &entries {
            let row = seg
                .find(SourceId(0), &e.path)
                .expect("find")
                .expect("present");
            assert_eq!(
                seg.view().expect("view").entry(row).expect("row").path,
                e.path
            );
        }
        assert_eq!(seg.find(SourceId(0), "/a/yok.rs").expect("find"), None);
    }

    #[test]
    fn a_killed_row_stops_being_found_and_the_bit_persists() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let entries = vec![entry("/a/one.rs", 300, 1), entry("/a/two.rs", 200, 2)];
        let mut seg = Live::write(tmp.path(), 1, 0, &build(&entries)).expect("write");
        let row = seg
            .find(SourceId(0), &entries[1].path)
            .expect("find")
            .expect("present");
        assert!(seg.kill(row));
        assert!(!seg.kill(row), "killing twice is not two removals");
        assert_eq!(seg.find(SourceId(0), &entries[1].path).expect("find"), None);
        assert_eq!(seg.live_rows(), 1);
        seg.save_alive(tmp.path()).expect("save");
        drop(seg);

        let seg = Live::open(tmp.path(), 1, 0).expect("reopen");
        assert_eq!(seg.live_rows(), 1, "the removal has to survive a restart");
        assert_eq!(seg.entries().expect("entries").count(), 1);
    }

    #[test]
    fn erasing_a_segment_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        Live::write(tmp.path(), 3, 0, &build(&[entry("/a/one.rs", 1, 1)])).expect("write");
        Live::erase(tmp.path(), 3);
        assert!(Live::open(tmp.path(), 3, 0).is_err());
        assert_eq!(
            std::fs::read_dir(tmp.path()).expect("read_dir").count(),
            0,
            "a segment is nine files and all nine go — the path order included, \
             or an index that has been folded once leaks one per fold"
        );
    }

    #[test]
    fn a_number_written_again_keeps_nothing_of_the_first() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let left = build(&[entry("/a/left.rs", 1, 1), entry("/b/over.rs", 2, 2)]);
        assert!(!left.porder.is_empty());
        Live::write(tmp.path(), 5, 0, &left).expect("write the crash's leftover");
        let mut again = build(&[entry("/c/new.rs", 3, 3)]);
        again.porder = Vec::new();
        let seg = Live::write(tmp.path(), 5, 0, &again).expect("write again");
        assert!(
            seg.porder.is_none(),
            "the leftover's order file was read as this one's"
        );
        let names: Vec<String> = seg.entries().expect("entries").map(|e| e.path).collect();
        assert_eq!(names, ["/c/new.rs"]);
    }

    /// Built onto the disk or in memory and then written: the same files. One
    /// with no rows, and one that could not be finished, leave none.
    #[test]
    fn a_segment_built_onto_the_disk_is_the_one_built_in_memory() {
        use crate::build::Entries;
        let files = |dir: &Path| {
            let mut all: Vec<(std::ffi::OsString, Vec<u8>)> = std::fs::read_dir(dir)
                .expect("list")
                .map(|f| f.expect("entry"))
                .map(|f| (f.file_name(), std::fs::read(f.path()).expect("read")))
                .collect();
            all.sort();
            all
        };
        let entries: Vec<Entry> = (0..300)
            .map(|i| entry(&format!("/a/{}/File{i}.rs", i % 7), i, i as u64))
            .collect();
        let mut pass = |emit: &mut dyn FnMut(&Entry)| entries.iter().for_each(emit);
        let (whole, parts) = (
            tempfile::tempdir().expect("tmpdir"),
            tempfile::tempdir().expect("tmpdir"),
        );
        let bytes = crate::build::build_sorted(&mut pass);
        Live::write(whole.path(), 1, 0, &bytes).expect("write");
        let built = Live::build(parts.path(), 1, 0, &mut Entries::new(&mut pass)).expect("build");
        assert_eq!(built.expect("rows").rows(), 300);
        assert_eq!(files(parts.path()), files(whole.path()));

        let none = tempfile::tempdir().expect("tmpdir");
        let empty = Live::build(none.path(), 1, 0, &mut Entries::new(&mut |_| {})).expect("build");
        assert!(empty.is_none());
        assert!(files(none.path()).is_empty());

        // A folder where the last file goes: everything before it was written.
        let blocked = part_path(none.path(), 1, "alive").join("in the way");
        std::fs::create_dir_all(&blocked).expect("mkdir");
        assert!(Live::build(none.path(), 1, 0, &mut Entries::new(&mut pass)).is_err());
        let left = std::fs::read_dir(none.path()).expect("list").count();
        assert_eq!(left, 1, "only the folder in the way");
    }
}
