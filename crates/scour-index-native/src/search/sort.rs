//! Sort keys: what a row is compared by for the column asked, and the order a
//! number's blocks are opened in.

use super::*;
use crate::columns::{BLOCK, Field};
use scour_core::text::{Folder, Unaccented};
use scour_core::{Hit, SortKey};

/// What a row sorts by, without its row being built. Sorting a million rows by
/// name used to allocate a million short `Vec`s, 1,666 ms; `Head` packs the first
/// bytes of the folded name into a number that orders identically.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SortValue {
    Num(i64),
    /// The first sixteen bytes of a name or an extension, big-endian: all of one
    /// or only its beginning, see [`SortValue::is_whole`].
    Head(u128),
    /// A path, whole: sixteen bytes of one are mostly directory.
    Text(Vec<u8>),
}

impl SortValue {
    /// Whether being equal to this is being the same, or only beginning alike.
    /// Sixteen bytes that end in a nought are all of a name, which holds none.
    pub(crate) fn is_whole(&self) -> bool {
        !matches!(self, SortValue::Head(head) if head & 0xff != 0)
    }
}

/// The first sixteen bytes, big-endian, so that comparing the numbers is
/// comparing the bytes. Shorter input is padded with zeroes, which sorts before
/// anything — the same as a shorter string.
fn head(bytes: &[u8]) -> u128 {
    let mut v = [0u8; 16];
    let n = bytes.len().min(16);
    v[..n].copy_from_slice(&bytes[..n]);
    u128::from_be_bytes(v)
}

/// What a row sorts by in the order of names or extensions, `folded` being its
/// folded name.
pub(super) fn name_key(seg: &Segment<'_>, row: usize, folded: &[u8], sort: SortKey) -> SortValue {
    SortValue::Head(head(match sort {
        SortKey::Ext => folded_extension(seg, row, folded),
        _ => folded,
    }))
}

/// What the merge compares a row by in a stored text order, built outside a
/// walk: the key a walk makes for the same row.
pub(crate) fn merge_key(seg: &Segment<'_>, row: usize, sort: SortKey) -> SortValue {
    match sort {
        SortKey::Name | SortKey::Ext => {
            let folded = seg.folded.get(row).unwrap_or_default();
            name_key(seg, row, folded.as_bytes(), sort)
        }
        SortKey::Path => {
            let name = seg.names.get(row).unwrap_or_default();
            SortValue::Text(seg.path(row, &name).into_bytes())
        }
        _ => SortValue::Num(0),
    }
}

/// The join [`Segment::path`] makes, into a buffer that has room.
pub(super) fn join(path: &mut Vec<u8>, dir: &str, name: &str) {
    path.extend_from_slice(dir.as_bytes());
    if !matches!(dir, "" | "/") {
        path.push(b'/');
    }
    path.extend_from_slice(name.as_bytes());
}

/// The column a numeric order reads, when there is one: the keys whose value is a
/// number a row stores, which is what lets the zone map bound a block without
/// decoding it. `Size` is here because [`zone_order`] widens the range to cover
/// the folder rollups.
pub(crate) fn sort_field(key: SortKey) -> Option<Field> {
    Some(match key {
        SortKey::Size => Field::Size,
        SortKey::Modified => Field::Mtime,
        SortKey::Created => Field::Ctime,
        SortKey::Accessed => Field::Atime,
        SortKey::Disk => Field::Disk,
        SortKey::Mode => Field::Mode,
        SortKey::Uid => Field::Uid,
        SortKey::Gid => Field::Gid,
        SortKey::Kind => Field::Kind,
        SortKey::Name | SortKey::Ext | SortKey::Path | SortKey::Relevance => return None,
    })
}

/// A sort value as the block order reads it: **smaller is better**, whichever
/// direction was asked for. The complement rather than the negation, because
/// `-i64::MIN` is not an `i64` — so what compares them needs no direction at all.
pub(crate) fn zone_key(value: i64, desc: bool) -> i64 {
    if desc { !value } else { value }
}

/// The blocks that may still reach the page, in the order a numeric sort wants
/// them, best first — the stored maximum descending, the minimum ascending,
/// decoding not one row. Ties break on the block number ascending, which is
/// load-bearing: stopping is sound only if every unopened block holds rows
/// *after* those already held.
pub(super) fn zone_order(
    seg: &Segment<'_>,
    field: Field,
    desc: bool,
    blocks: &[u32],
    folders: &[(u32, i64)],
    page: &Page,
) -> Vec<(i64, u32)> {
    let rollups = field == Field::Size && !folders.is_empty();
    let from = blocks.first().map_or(0, |&block| block * BLOCK as u32);
    let mut at = folders.partition_point(|&(row, _)| row < from);
    let mut out: Vec<(i64, u32)> = Vec::new();
    for &block in blocks {
        // A block the header cannot describe is one nothing may be concluded
        // about, so it reaches everything and is opened first.
        let (lo, hi) = seg
            .cols
            .block_range(field, block as usize)
            .unwrap_or((i64::MIN, i64::MAX));
        let mut reach = if desc { hi } else { lo };
        if rollups {
            let from = block as usize * BLOCK;
            let to = from + BLOCK;
            while at < folders.len() && (folders[at].0 as usize) < from {
                at += 1;
            }
            let mut j = at;
            while j < folders.len() && (folders[j].0 as usize) < to {
                reach = if desc {
                    reach.max(folders[j].1)
                } else {
                    reach.min(folders[j].1)
                };
                j += 1;
            }
        }
        let reach = zone_key(reach, desc);
        if page.admits(reach, block) {
            out.push((reach, block));
        }
    }
    // The derived order on the pair is already the one wanted — reach first, block
    // number to break it — which is why the key is complemented rather than
    // compared through a closure that asks the direction per comparison.
    out.sort_unstable();
    out
}

pub(crate) fn sort_hits(hits: &mut [Hit], key: SortKey, desc: bool, terms: &[&str]) {
    // Text keys are computed once a row, not once a comparison: folding inside
    // the comparator costs O(n log n) folds for a page of forty, and measured
    // 260 ms.
    let mut keyed: Vec<(Option<String>, i64, Hit)> = std::mem::take(&mut hits.to_vec())
        .into_iter()
        .map(|h| {
            let k = match key {
                SortKey::Name => Some(Unaccented.fold(h.name())),
                SortKey::Ext => Some(scour_core::ext_of(h.name())),
                _ => None,
            };
            // Scored again here rather than carried: this merges rows from
            // several segments, each scored against the same terms.
            let r = if key == SortKey::Relevance {
                let folded: Vec<Needle> = terms
                    .iter()
                    .map(|t| Needle::new(&Unaccented.fold(t)))
                    .collect();
                // The distance is recomputed from the path because a `Hit` carries
                // no directory number. Same function, same answer.
                let steps = crate::dirs::steps_of(crate::dirs::dir_part(&h.path));
                relevance(Unaccented.fold(h.name()).as_bytes(), &folded, steps)
            } else {
                0
            };
            (k, r, h)
        })
        .collect();

    keyed.sort_unstable_by(|(ka, ra, a), (kb, rb, b)| {
        let o = match key {
            SortKey::Relevance => ra.cmp(rb),
            SortKey::Name | SortKey::Ext => ka.cmp(kb),
            SortKey::Path => a.path.cmp(&b.path),
            SortKey::Size => a.meta.size.cmp(&b.meta.size),
            SortKey::Modified => a.meta.mtime.cmp(&b.meta.mtime),
            SortKey::Created => a.meta.ctime.cmp(&b.meta.ctime),
            SortKey::Accessed => a.meta.atime.cmp(&b.meta.atime),
            SortKey::Kind => a.kind.cmp(&b.kind),
            SortKey::Mode => a.meta.mode.cmp(&b.meta.mode),
            SortKey::Uid => a.meta.uid.cmp(&b.meta.uid),
            SortKey::Gid => a.meta.gid.cmp(&b.meta.gid),
            SortKey::Disk => a.meta.disk.cmp(&b.meta.disk),
        };
        let o = if desc { o.reverse() } else { o };
        // The stored order breaks the tie: newest first, then path. Not the path
        // alone — on a low-cardinality key like `kind` that makes the whole result
        // set one tie group.
        o.then_with(|| b.meta.mtime.cmp(&a.meta.mtime))
            .then_with(|| a.path.cmp(&b.path))
    });
    for (slot, (_, _, h)) in hits.iter_mut().zip(keyed) {
        *slot = h;
    }
}
