//! Anything that can store entries and answer questions about them.

use std::fmt::Debug;

use crate::types::{
    ApplyReport, Change, Error, FacetRequest, FacetResponse, Hit, IndexStats, MaintReport,
    Maintenance, Result, ScanRequest, SearchRequest, SearchResponse, SourceId, UsageRequest,
    UsageResponse,
};

/// An index over entries. Requests arrive typed, built from an
/// [`Ast`](crate::types::Ast), never as a string. `&self` throughout: searches run
/// concurrently, and overlapping commits corrupt an index, so writes serialise.
pub trait Index: Send + Sync + Debug {
    /// Apply a stream of changes. Not durable until [`Index::commit`].
    ///
    /// Removals take effect for searches immediately, before that commit.
    fn apply(&self, changes: &mut dyn Iterator<Item = Change>) -> Result<ApplyReport>;

    /// Start a reconciliation pass and return its number. Every entry upserted
    /// afterwards is stamped with it; sweeping what is not stamped is how files
    /// deleted while nothing was watching are noticed.
    fn begin_generation(&self) -> Result<u64>;

    /// Remove everything **this source** has under `under` that is not stamped with
    /// `generation`; returns how many went. One call per finished scan with every root
    /// it vouched for — the first consumes the pass's notes — and rows under `spare`,
    /// the subtrees that walk could not enter, are left alone. Like `apply`, searched
    /// at once and durable at the next [`Index::commit`].
    fn sweep(
        &self,
        source: SourceId,
        under: &[String],
        generation: u64,
        spare: &crate::types::PrefixSet,
    ) -> Result<u64>;

    /// [`Index::sweep`] for every source of one pass at once, `(source, roots)`
    /// each: what several walks sharing a generation end with. The default
    /// sweeps them one by one, which is only right for an index whose sweep
    /// does not consume the pass's notes.
    fn sweep_many(
        &self,
        parts: &[(crate::types::SourceId, Vec<String>)],
        generation: u64,
        spare: &crate::types::PrefixSet,
    ) -> Result<u64> {
        let mut gone = 0;
        for (source, under) in parts {
            gone += self.sweep(*source, under, generation, spare)?;
        }
        Ok(gone)
    }

    /// End a pass that will not be swept and throw away what it noted. A walk that
    /// could not look must not sweep, but must still end: notes left behind pin
    /// their segments against compaction for good.
    fn abandon_generation(&self, _generation: u64) -> Result<()> {
        Ok(())
    }

    /// Make everything applied so far durable and visible to new readers.
    /// Tens of milliseconds, so callers batch rather than commit per change.
    fn commit(&self) -> Result<()>;

    /// Make everything applied so far visible to new readers, without promising
    /// it survives a crash: for the once-a-second path, which a sync apiece made
    /// the busiest writer on the disk. [`Index::commit`] writes it down. An index
    /// with nothing cheaper to offer commits.
    fn publish(&self) -> Result<()> {
        self.commit()
    }

    /// Stop holding memory a later read can have back cheaply — for an index of
    /// mapped files, the pages a walk read end to end. Nothing is lost. While
    /// somebody reads a page again and again, `in_use`, what each one asks for
    /// is kept.
    fn release_memory(&self, _in_use: bool) {}

    /// How many rows a pass wrote as new or changed — what it found that was not
    /// already known. Beside a sweep's count, it says whether a walk was needed.
    fn fresh(&self, _generation: u64) -> u64 {
        0
    }

    /// Remove every row, whatever source put it here: the index is empty after,
    /// and the next walk fills it from the disks. Returns how many rows went.
    fn clear(&self) -> Result<u64> {
        Err(Error::unsupported("clearing the index"))
    }

    /// Remove everything one source ever put here. Returns how many rows went.
    /// For a source no longer configured: a sweep needs a walk, and a source that
    /// is gone will never walk again. Defaults to nothing removed.
    fn forget(&self, _source: SourceId) -> Result<u64> {
        Ok(0)
    }

    /// Remove what one source put here outside every one of `roots`: a root
    /// taken out of a source is never walked again, so nothing would sweep it.
    /// Returns how many rows went. Defaults to nothing removed.
    fn forget_outside(&self, _source: SourceId, _roots: &[String]) -> Result<u64> {
        Ok(0)
    }

    fn search(&self, req: &SearchRequest) -> Result<SearchResponse>;

    /// Every matching row, one at a time, for a caller that will not keep them.
    /// Unbounded, and not assembled from pages: a page costs a walk to its offset, so
    /// paging the set is quadratic. `f` returns false to stop; the order is arbitrary.
    fn scan(&self, _req: &ScanRequest, _f: &mut dyn FnMut(&Hit) -> bool) -> Result<u64> {
        Err(Error::unsupported("streaming the whole matching set"))
    }

    fn facets(&self, req: &FacetRequest) -> Result<FacetResponse>;

    /// What each of these folders weighs: bytes on disk, and how many files.
    /// Batched because one page holds many folders. Hard links count once, so this
    /// agrees with [`Index::usage`]. `None` is *not known*, which is not zero.
    fn subtree_sizes(&self, paths: &[String]) -> Result<Vec<Option<(u64, u64)>>> {
        Ok(vec![None; paths.len()])
    }

    fn stats(&self) -> Result<IndexStats>;

    fn maintain(&self, level: Maintenance) -> Result<MaintReport>;

    /// What a subtree weighs, and what is inside it. Defaults to a refusal rather
    /// than a walk; [`Caps`](crate::types::Caps) says whether an index answers it.
    fn usage(&self, _req: &UsageRequest) -> Result<UsageResponse> {
        Err(Error::unsupported("disk usage"))
    }

    /// Sizes in bytes at or above `min_size` shared by at least two files, mapped to
    /// how many files hold each size. Implementations should avoid decoding names.
    fn shared_sizes(
        &self,
        min_size: u64,
        stop: &dyn Fn() -> bool,
    ) -> Result<std::collections::HashMap<u64, u32>> {
        let mut counts = std::collections::HashMap::new();
        let req = ScanRequest {
            query: crate::types::Ast {
                groups: vec![
                    crate::types::Group {
                        alts: vec![(false, crate::types::Match::IsDir(false))],
                    },
                    crate::types::Group {
                        alts: vec![(
                            false,
                            crate::types::Match::Size(
                                crate::types::Cmp::Ge,
                                min_size.min(i64::MAX as u64) as i64,
                            ),
                        )],
                    },
                ],
                ..Default::default()
            },
        };
        self.scan(&req, &mut |hit| {
            if !hit.is_dir && hit.meta.size >= 0 {
                let slot = counts.entry(hit.meta.size as u64).or_insert(0u32);
                *slot = slot.saturating_add(1);
            }
            !stop()
        })?;
        counts.retain(|_, n| *n > 1);
        Ok(counts)
    }
}
