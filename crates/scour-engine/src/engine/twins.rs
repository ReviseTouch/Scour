//! Files that share a size: the cheap half of finding a copy. A row is told how
//! many files the index holds of its exact size, from a count kept here and
//! made again at most once a [`TWINS_STAND`]; nothing is read for it. Whether
//! two of them hold the same bytes is [`Engine::copies`], asked of one file.

use super::*;
use scour_core::{Cmp, Group, Match, Page, SearchRequest, SearchResponse, SortKey};
use std::collections::HashMap;

/// How long a count stands once the index has moved. Making it is a walk of
/// every file over the floor, 0.9 s on 7.7 million rows; a row a minute late
/// says "maybe a copy" a minute late.
const TWINS_STAND: Duration = Duration::from_secs(60);

/// How many files of one size a row's copies list. A size held by more is
/// rarely a copy of anything; the total is said all the same.
pub const COPIES_LISTED: u32 = 100;

/// How much may be read holding one file against the rest of its size: two
/// files of four gigabytes, read whole. Past it a pair whose ends agree is said
/// to, and no more.
pub const COPIES_BUDGET: u64 = 8 << 30;

/// The count, and when it was made.
#[derive(Default)]
pub(super) struct Twins {
    /// The smallest file counted, in bytes; zero is off.
    floor: u64,
    /// Sizes held by more than one file, and by how many.
    shared: Arc<HashMap<u64, u32>>,
    /// When the count was made and the revision it saw; none before the first.
    made: Option<(Instant, u64)>,
    /// A count is being made: one at a time.
    making: bool,
}

impl Twins {
    pub(super) fn release_memory(&mut self) {
        if !self.making {
            self.shared = Arc::default();
            self.made = None;
        }
    }
}
/// What a file is to the others of its size.
#[derive(Debug, Clone, Default)]
pub struct Copies {
    pub size: u64,
    /// The other files of that size, by path, up to [`COPIES_LISTED`].
    pub others: Vec<String>,
    /// How many others there are, the listing's limit aside.
    pub total: u64,
    /// What each of `others` is to the file asked about, in their order; empty
    /// when nothing was read.
    pub verdicts: Vec<scour_dupes::Verdict>,
    /// Bytes read deciding them.
    pub read: u64,
}

impl Engine {
    /// Whether rows say how many files share their size, and from what size up:
    /// `None` is off, and nothing is counted.
    pub fn set_twins(&self, floor: Option<u64>) {
        let floor = floor.unwrap_or(0);
        let mut twins = self.shared.twins.lock();
        if twins.floor == floor {
            return;
        }
        // A count still being made for the old floor is dropped when it lands.
        *twins = Twins {
            floor,
            making: twins.making,
            ..Twins::default()
        };
        drop(twins);
        self.shared.touched_now();
    }

    /// Each file on this page told how many share its size, from the count as
    /// it stands; a count made again, behind the answer, when it has gone stale.
    pub(super) fn count_twins(&self, res: &mut SearchResponse) {
        if res.hits.is_empty() {
            return;
        }
        let mut twins = self.shared.twins.lock();
        let floor = twins.floor;
        if floor == 0 {
            return;
        }
        let revision = self.shared.revision.load(Ordering::Acquire);
        let stale = match twins.made {
            None => true,
            Some((at, seen)) => seen != revision && at.elapsed() >= TWINS_STAND,
        };
        if stale && !twins.making {
            twins.making = true;
            let shared = Arc::clone(&self.shared);
            let spawned = std::thread::Builder::new()
                .name("scour-twins".into())
                .spawn(move || make_twins(&shared, floor));
            if spawned.is_err() {
                twins.making = false;
            }
        }
        let counted = Arc::clone(&twins.shared);
        drop(twins);
        for hit in &mut res.hits {
            let size = hit.meta.size;
            // A zip's member is no file of the index: its size is not counted.
            if hit.is_dir
                || size < 0
                || (size as u64) < floor
                || scour_core::path::split_archive_member(&hit.path).is_some()
            {
                continue;
            }
            hit.twins = counted.get(&(size as u64)).copied().unwrap_or(0);
        }
    }

    /// The other files of this one's size, and — when `read` — what each is to
    /// it, read as the person asking. `size` is what the index said; a file
    /// that has changed since is said to differ.
    pub fn copies(&self, path: &str, size: u64, read: bool) -> Result<Copies> {
        if scour_core::path::split_archive_member(path).is_some() {
            return Ok(Copies {
                size,
                ..Copies::default()
            });
        }
        self.shared.reading();
        let target_size = size.min(i64::MAX as u64) as i64;
        let found = self.shared.index.search(&SearchRequest {
            query: scour_core::Ast {
                groups: vec![
                    Group {
                        alts: vec![(false, Match::IsDir(false))],
                    },
                    Group {
                        alts: vec![(false, Match::Size(Cmp::Eq, target_size))],
                    },
                ],
                ..Default::default()
            },
            sort: SortKey::Path,
            descending: false,
            page: Page {
                offset: 0,
                limit: COPIES_LISTED + 1,
                count_cap: u32::MAX,
            },
        })?;
        let mine = found.hits.iter().any(|h| h.path == path);
        if !mine {
            let _ = self.stat(path)?;
        }
        let mut others: Vec<String> = found
            .hits
            .into_iter()
            .map(|h| h.path)
            .filter(|p| p != path)
            .collect();
        others.truncate(COPIES_LISTED as usize);
        let total = found.total.saturating_sub(u64::from(mine));
        let (verdicts, bytes) = if read && !others.is_empty() {
            let enter = self.shared.enter.read().clone();
            let one_os = scour_core::path::to_path(path);
            let others_os: Vec<std::path::PathBuf> = others
                .iter()
                .map(|p| scour_core::path::to_path(p))
                .collect();
            std::thread::scope(|s| {
                s.spawn(|| {
                    // Held until the thread ends: the reading is the asker's.
                    let _as = match enter.as_ref().map(|enter| enter()) {
                        Some(Err(())) => {
                            return (vec![scour_dupes::Verdict::Unreadable; others.len()], 0);
                        }
                        Some(Ok(held)) => held,
                        None => None,
                    };
                    scour_dupes::against_paths(&one_os, &others_os, COPIES_BUDGET)
                })
                .join()
                .unwrap_or_else(|_| (vec![scour_dupes::Verdict::Unreadable; others.len()], 0))
            })
        } else {
            (Vec::new(), 0)
        };
        Ok(Copies {
            size,
            others,
            total,
            verdicts,
            read: bytes,
        })
    }
}

/// Count the sizes of every file over the floor, and keep those held by more
/// than one. The rows on screen are asked again only if that changed something.
fn make_twins(shared: &Shared, floor: u64) {
    shared.reading();
    let before = shared.revision.load(Ordering::Acquire);
    let walked = shared
        .index
        .shared_sizes(floor, &|| shared.stop.load(Ordering::Relaxed));
    let mut twins = shared.twins.lock();
    twins.making = false;
    if twins.floor != floor {
        return;
    }
    let mut seen = before;
    if let Ok(all) = walked
        && *twins.shared != all
    {
        twins.shared = Arc::new(all);
        shared.touched();
        // Its own bump is not a change to count again for; anybody else's is.
        if shared.revision.load(Ordering::Acquire) == before + 1 {
            seen = before + 1;
        }
    }
    twins.made = Some((Instant::now(), seen));
}
