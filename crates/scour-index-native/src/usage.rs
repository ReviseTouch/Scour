//! What a subtree weighs, without walking the filesystem.
//!
//! Directory numbers are handed out in sorted path order, so the table is a
//! depth-first walk and a stack of open ancestors is the hierarchy. Own totals
//! merge by path across segments first: a directory is numbered per segment.

use std::collections::HashMap;
use std::time::Instant;

use scour_core::{AGE_BANDS, DirUsage, Result, UsageRequest, UsageResponse};

use crate::columns::{BLOCK, Field};
use crate::parts::{Stretches, shared};
use crate::search::{Plan, Segment, Sieve, blocks_worth_opening};

const DAY: i64 = 86_400;

/// Which age band a file modified `ago` seconds back belongs to.
fn band(ago: i64) -> usize {
    match ago {
        a if a < DAY => 0,
        a if a < 7 * DAY => 1,
        a if a < 30 * DAY => 2,
        a if a < 180 * DAY => 3,
        a if a < 365 * DAY => 4,
        _ => 5,
    }
}

/// What sits directly in one directory.
#[derive(Default, Clone, Copy)]
struct Own {
    bytes: u64,
    disk: u64,
    files: u64,
    age: [u64; AGE_BANDS],
}

impl Own {
    fn add(&mut self, other: &Own) {
        self.bytes += other.bytes;
        self.disk += other.disk;
        self.files += other.files;
        for (slot, v) in self.age.iter_mut().zip(other.age) {
            *slot += v;
        }
    }
}

/// The accumulator a caller drives one segment at a time:
/// [`Rollup::add_segment`] is the linear pass over rows, and [`Rollup::finish`]
/// sorts the paths and walks the tree.
pub struct Rollup<'a> {
    req: &'a UsageRequest,
    now: i64,
    scope: String,
    /// Own totals by directory path, merged across every segment.
    own: HashMap<String, Own>,
}

impl<'a> Rollup<'a> {
    pub fn new(req: &'a UsageRequest, now: i64) -> Rollup<'a> {
        Rollup {
            req,
            now,
            scope: scope_of(&req.path),
            own: HashMap::new(),
        }
    }

    /// Is this path the scope or below it?
    fn in_scope(&self, path: &str) -> bool {
        if self.scope.is_empty() {
            return true;
        }
        path == self.scope || strictly_below(path, &self.scope)
    }

    /// Accumulate one segment's rows.
    /// Directory numbers are resolved to paths once each, not once per row, and
    /// a directory is entered whether or not it holds a match: dropping the
    /// empty ones rolls a match up into a grandparent. The directory loop is
    /// the cost, not the row walk — 376 ms unfiltered over 2,228,623 rows and
    /// 243 ms for a query matching nothing; scoped to a folder, 57 and 13.9 ms.
    pub fn add_segment(&mut self, seg: &Segment<'_>) -> Result<()> {
        let n_dirs = seg.dirs.len();
        let scope = (!self.scope.is_empty()).then(|| seg.dirs.subtree(&self.scope));
        let slots: Vec<u32> = (0..n_dirs as u32)
            .map(|id| match &scope {
                Some(scope) if !scope.contains(id) => OUT,
                _ => id,
            })
            .collect();
        let per_dir = weigh(seg, self.req, self.now, &slots, n_dirs)?;

        for (id, o) in per_dir.iter().enumerate() {
            // A directory with nothing directly in it is still an ancestor the
            // rollup needs, and its path is what the stack closes against.
            if slots[id] == OUT {
                continue;
            }
            let Some(path) = seg.dirs.get(id as u32) else {
                continue;
            };
            self.own.entry(path).or_default().add(o);
        }
        Ok(())
    }

    /// Roll the own-totals up the tree and answer.
    pub fn finish(mut self, started: Instant) -> Result<UsageResponse> {
        let mut dirs: Vec<(String, Own)> = std::mem::take(&mut self.own).into_iter().collect();
        dirs.sort_unstable_by(|a, b| a.0.cmp(&b.0));

        // Sorted by path: a directory not under the top of the stack closes it,
        // and closing adds its total to whatever is below.
        let mut total: Vec<Own> = dirs.iter().map(|(_, o)| *o).collect();
        let mut stack: Vec<usize> = Vec::new();
        for id in 0..dirs.len() {
            while let Some(&top) = stack.last() {
                if strictly_below(&dirs[id].0, &dirs[top].0) {
                    break;
                }
                stack.pop();
                if let Some(&parent) = stack.last() {
                    let child = total[top];
                    total[parent].add(&child);
                }
            }
            stack.push(id);
        }
        while let Some(top) = stack.pop() {
            if let Some(&parent) = stack.last() {
                let child = total[top];
                total[parent].add(&child);
            }
        }

        let usage = |i: usize| DirUsage {
            path: dirs[i].0.clone(),
            bytes: total[i].bytes,
            disk: total[i].disk,
            files: total[i].files,
            age: total[i].age,
        };

        // With no scope there is no single root: taking the first row gives
        // `/home` alone on an index of `/home/hasan` and `/mnt/depo`. An
        // unscoped roll-up sums the *maximal* directories — those with no
        // ancestor in the set — under a root named by the empty path.
        let (root, mut children) = if self.scope.is_empty() {
            // Every maximal so far, not just the last: `-` is 0x2D and `/` is
            // 0x2F, so `/a-b` sorts between `/a` and `/a/x`. The list holds the
            // source roots, so this stays linear in the rows.
            let mut tops: Vec<usize> = Vec::new();
            for i in 0..dirs.len() {
                if tops.iter().any(|&t| strictly_below(&dirs[i].0, &dirs[t].0)) {
                    continue;
                }
                tops.push(i);
            }
            let mut all = Own::default();
            for &i in &tops {
                all.add(&total[i]);
            }
            (
                DirUsage {
                    path: String::new(),
                    bytes: all.bytes,
                    disk: all.disk,
                    files: all.files,
                    age: all.age,
                },
                tops.into_iter().map(usage).collect::<Vec<DirUsage>>(),
            )
        } else {
            let root = (0..dirs.len())
                .find(|&i| self.in_scope(&dirs[i].0))
                .map(usage)
                .unwrap_or_default();
            let kids = (0..dirs.len())
                .filter(|&i| is_child(&dirs[i].0, &root.path))
                .map(usage)
                .collect::<Vec<DirUsage>>();
            (root, kids)
        };
        let child_count = children.len() as u32;
        children.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
        children.truncate(self.req.top.max(1) as usize);

        Ok(UsageResponse {
            root,
            children,
            child_count,
            took_us: started.elapsed().as_micros() as u64,
        })
    }
}

/// A scoped report, which is what every caller but `scour du` with no path
/// asks for: the scope's total and its children's. **Kept per child, not per
/// directory.** The general roll-up gave every directory of the scope a path
/// and a total — 700,000 strings in a map under a home folder, a 280 MB peak
/// and 670 ms — and then read two levels of it. Here a directory is sent to
/// the child it lies under as the table is read in order, and a row is
/// charged to that child: a few dozen totals, merged by name across segments.
pub struct Children<'a> {
    req: &'a UsageRequest,
    now: i64,
    scope: String,
    /// The scope's own row, wherever any segment holds a directory of it.
    root: Option<Own>,
    /// By child name: what lies at or below `scope/name`.
    kids: HashMap<String, Own>,
}

/// Where the rows of a directory nobody asked about are charged.
const OUT: u32 = u32::MAX;
/// Where a scope's own rows are; its children have the numbers after.
const ROOT: u32 = 0;

impl<'a> Children<'a> {
    /// `None` for a request this cannot answer: one without a scope, whose
    /// root is every source's and whose children are the maximal directories.
    pub fn new(req: &'a UsageRequest, now: i64) -> Option<Children<'a>> {
        let scope = scope_of(&req.path);
        (!scope.is_empty()).then(|| Children {
            req,
            now,
            scope,
            root: None,
            kids: HashMap::new(),
        })
    }

    pub fn add_segment(&mut self, seg: &Segment<'_>) -> Result<()> {
        let n_dirs = seg.dirs.len();
        let within = seg.dirs.subtree(&self.scope);
        if within.own.is_none() && within.below.is_empty() {
            return Ok(());
        }
        let mut bucket = vec![OUT; n_dirs];
        if let Some(own) = within.own
            && let Some(slot) = bucket.get_mut(own as usize)
        {
            *slot = ROOT;
        }
        // The children this segment knows, in the order first met. A
        // directory's path is `scope/child[/…]`; runs of one child are long,
        // so the last child is compared before the map is asked.
        let mut names: Vec<Box<[u8]>> = Vec::new();
        let mut number: HashMap<Box<[u8]>, u32> = HashMap::new();
        let head = self.scope.trim_end_matches('/').len() + 1;
        let below = within.below.start as usize..within.below.end as usize;
        seg.dirs.each_bytes_in(below, |id, path| {
            let Some(rest) = path.get(head..) else {
                return;
            };
            let child = rest.split(|&b| b == b'/').next().unwrap_or(rest);
            let at = match names.last() {
                Some(last) if &**last == child => names.len() as u32,
                _ => match number.get(child) {
                    Some(&at) => at,
                    None => {
                        let at = names.len() as u32 + 1;
                        names.push(child.into());
                        number.insert(child.into(), at);
                        at
                    }
                },
            };
            if let Some(slot) = bucket.get_mut(id) {
                *slot = at;
            }
        });

        let owns = weigh(seg, self.req, self.now, &bucket, names.len() + 1)?;
        let (root, kids) = owns.split_first().expect("the scope's own slot");

        // A directory the scope holds, even an empty one, is a child the old
        // roll-up listed, and the scope is a root once any segment holds it.
        self.root.get_or_insert_with(Own::default).add(root);
        for (name, own) in names.iter().zip(kids) {
            self.kids
                .entry(String::from_utf8_lossy(name).into_owned())
                .or_default()
                .add(own);
        }
        Ok(())
    }

    pub fn finish(self, started: Instant) -> Result<UsageResponse> {
        let Some(mut total) = self.root else {
            return Ok(UsageResponse {
                took_us: started.elapsed().as_micros() as u64,
                ..UsageResponse::default()
            });
        };
        let usage = |path: String, o: &Own| DirUsage {
            path,
            bytes: o.bytes,
            disk: o.disk,
            files: o.files,
            age: o.age,
        };
        for own in self.kids.values() {
            total.add(own);
        }
        let mut children: Vec<DirUsage> = self
            .kids
            .iter()
            .map(|(name, own)| {
                let base = self.scope.trim_end_matches('/');
                usage(format!("{base}/{name}"), own)
            })
            .collect();
        let child_count = children.len() as u32;
        children.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
        children.truncate(self.req.top.max(1) as usize);
        Ok(UsageResponse {
            root: usage(self.scope.clone(), &total),
            children,
            child_count,
            took_us: started.elapsed().as_micros() as u64,
        })
    }
}

/// A report with no scope, which `scour du` and a report opened on everything
/// ask for: every source's total, and its maximal directories — those with no
/// ancestor anywhere in the index, here one, `/`. The general roll-up named
/// and totalled every directory to find them, a 324 MB peak. A directory is
/// sent to the topmost of its ancestors this segment's table holds instead,
/// and the few tops are merged across segments by path.
pub struct Everything<'a> {
    req: &'a UsageRequest,
    now: i64,
    /// Every segment's tops, by path, with what lies at or below them there.
    tops: HashMap<String, Own>,
}

impl<'a> Everything<'a> {
    pub fn new(req: &'a UsageRequest, now: i64) -> Option<Everything<'a>> {
        scope_of(&req.path).is_empty().then(|| Everything {
            req,
            now,
            tops: HashMap::new(),
        })
    }

    /// `false` for a segment whose table cannot be read, which the caller then
    /// answers the general way.
    pub fn add_segment(&mut self, seg: &Segment<'_>) -> Result<bool> {
        // In path order an ancestor comes first, so a directory under none of
        // the tops so far is one, and what lies below it is one stretch.
        let mut tops: Vec<String> = Vec::new();
        let mut bucket = vec![OUT; seg.dirs.len()];
        for id in 0..bucket.len() {
            if bucket[id] != OUT {
                continue;
            }
            let Some(path) = seg.dirs.get(id as u32) else {
                return Ok(false);
            };
            bucket[id] = tops.len() as u32;
            // Rows that lie in no directory have nobody below them.
            if !path.is_empty() {
                let below = seg.dirs.subtree(&path).below;
                if let Some(below) = bucket.get_mut(below.start as usize..below.end as usize) {
                    below.fill(tops.len() as u32);
                }
            }
            tops.push(path);
        }
        let owns = weigh(seg, self.req, self.now, &bucket, tops.len())?;
        for (path, own) in tops.into_iter().zip(&owns) {
            self.tops.entry(path).or_default().add(own);
        }
        Ok(true)
    }

    pub fn finish(self, started: Instant) -> Result<UsageResponse> {
        let mut tops: Vec<(String, Own)> = self.tops.into_iter().collect();
        tops.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        // One segment's top may sit below another's: the maximal ones, in the
        // general roll-up's own pass, each taking what is below it.
        let mut maximal: Vec<(String, Own)> = Vec::new();
        for (path, own) in tops {
            match maximal
                .iter_mut()
                .find(|(top, _)| strictly_below(&path, top))
            {
                Some((_, total)) => total.add(&own),
                None => maximal.push((path, own)),
            }
        }
        let usage = |path: String, o: &Own| DirUsage {
            path,
            bytes: o.bytes,
            disk: o.disk,
            files: o.files,
            age: o.age,
        };
        let mut all = Own::default();
        for (_, own) in &maximal {
            all.add(own);
        }
        let child_count = maximal.len() as u32;
        let mut children: Vec<DirUsage> = maximal
            .iter()
            .map(|(path, own)| usage(path.clone(), own))
            .collect();
        children.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
        children.truncate(self.req.top.max(1) as usize);
        Ok(UsageResponse {
            root: usage(String::new(), &all),
            children,
            child_count,
            took_us: started.elapsed().as_micros() as u64,
        })
    }
}

/// Slots past which a table of them a thread would weigh more than it saves.
const SLOTS_SHARED: usize = 16_384;

/// What the matching files weigh, each charged to its directory's slot, or to
/// none for [`OUT`]. One walk for all three reports, so that a filtered one and
/// an unfiltered one cannot drift apart.
fn weigh(
    seg: &Segment<'_>,
    req: &UsageRequest,
    now: i64,
    slots: &[u32],
    n: usize,
) -> Result<Vec<Own>> {
    let plan = Plan::compile(&req.query, seg)?;
    let blocks = blocks_worth_opening(seg, &plan);
    let work = |stretches: &Stretches| {
        let mut sieve = Sieve::new(seg, &plan);
        let mut costs = Costs::default();
        let mut owns = vec![Own::default(); n];
        while let Some(stretch) = stretches.next() {
            for &block in &blocks[stretch] {
                let block = block as usize;
                // A directory's own size is its entry table, not what it holds.
                let files = sieve.matching(block) & !seg.dirs_in(block);
                costs.charge(seg, block, files, now, slots, &mut owns);
            }
        }
        owns
    };
    let mut parts = if n <= SLOTS_SHARED {
        shared(blocks.len(), work)
    } else {
        vec![work(&Stretches::of(blocks.len(), false))]
    };
    let mut all = parts.pop().unwrap_or_default();
    for part in parts {
        for (to, from) in all.iter_mut().zip(&part) {
            to.add(from);
        }
    }
    Ok(all)
}

/// One block of the columns a file's weight is read from.
#[derive(Default)]
struct Costs {
    dirs: [i64; BLOCK],
    links: [i64; BLOCK],
    sizes: [i64; BLOCK],
    disks: [i64; BLOCK],
    dates: [i64; BLOCK],
}

impl Costs {
    /// Charge these rows of a block, each to the slot of its directory.
    fn charge(
        &mut self,
        seg: &Segment<'_>,
        block: usize,
        mut files: u32,
        now: i64,
        slots: &[u32],
        owns: &mut [Own],
    ) {
        if files == 0 {
            return;
        }
        let slot_of = |dir: i64| slots.get(dir as u32 as usize).copied().unwrap_or(OUT);
        if let Some((lo, hi)) = seg.cols.block_range(Field::DirId, block)
            && lo == hi
            && slot_of(lo) == OUT
        {
            return;
        }
        for (field, values) in [
            (Field::DirId, &mut self.dirs),
            (Field::Links, &mut self.links),
            (Field::Size, &mut self.sizes),
            (Field::Disk, &mut self.disks),
            (Field::Mtime, &mut self.dates),
        ] {
            seg.cols.decode(field, block, values);
        }
        while files != 0 {
            let i = files.trailing_zeros() as usize;
            files &= files - 1;
            let Some(own) = owns.get_mut(slot_of(self.dirs[i]) as usize) else {
                continue;
            };
            // One name's share of a file that may have several.
            let share = |of: i64| match self.links[i] {
                ..=1 => of.max(0) as u64,
                links => of.max(0) as u64 / links as u64,
            };
            let bytes = share(self.sizes[i]);
            own.bytes += bytes;
            own.disk += share(self.disks[i]);
            own.files += 1;
            own.age[band(now - self.dates[i])] += bytes;
        }
    }
}

/// The directory a request names, without a trailing slash; `/` stays `/`, the
/// filesystem's root, and only the empty path means every source at once.
fn scope_of(path: &str) -> String {
    match path.trim_end_matches('/') {
        "" if !path.is_empty() => "/".to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

/// Is `path` **strictly** below `prefix`? Not [`scour_core::under`]: a rollup
/// asks what a directory *contains*, so it is not one of its own children.
fn strictly_below(path: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return false;
    }
    let p = prefix.trim_end_matches('/');
    if p.is_empty() {
        return path.len() > 1 && path.starts_with('/');
    }
    path.len() > p.len() && path.starts_with(p) && path.as_bytes()[p.len()] == b'/'
}

/// Is `path` one level below `parent`?
fn is_child(path: &str, parent: &str) -> bool {
    strictly_below(path, parent) && !path[parent.trim_end_matches('/').len() + 1..].contains('/')
}

#[cfg(test)]
mod tests;
