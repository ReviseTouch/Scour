//! The reading thread: candidates a batch at a time, in the order asked for,
//! each file read unless an earlier reading of the query already knows it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use scour_core::{Error, FoundLine, Group, Hit, Match, Page, Result, SearchRequest, Unread};
use scour_grep::{Expr, Ground, Options, Outcome, Skip};
use scour_zipcache::Candidate;

use super::memo::{Learnt, Memo, Verdict, key};
use super::{BATCH, Contents, FIRST, FOUND_PER_FILE, Lent, Reading, TOLD_EVERY, WIDEST};

/// What a reading done again starts from: the earlier one's verdicts, and
/// how far it got.
pub(super) struct Redo {
    pub(super) memo: Memo,
    /// Candidates the earlier one settled, on disk and in `.zip`s; None when
    /// it settled every one.
    pub(super) reach: Option<(u32, usize)>,
    /// When the earlier one began, unix seconds: a candidate changed since
    /// then is new to it.
    pub(super) since: i64,
}

pub(super) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone, Copy)]
enum Leg {
    Zip,
    Disk,
}

/// What an earlier reading knows of each row of a batch, and how many rows
/// this one may walk.
struct Sorted {
    known: Vec<Option<Verdict>>,
    /// Each row's key, when there is an earlier reading to look it up in.
    keys: Vec<u64>,
    fresh: Vec<bool>,
    cut: usize,
}

/// One batch, settled.
#[derive(Default)]
struct Settled {
    /// Rows settled from the front: all of them unless the reading stopped.
    read: usize,
    rows: Vec<(usize, Vec<FoundLine>)>,
    unread: Unread,
    learnt: Learnt,
    /// Settled rows the earlier reading could not have seen.
    fresh: usize,
}

/// One pass over a reading's candidates.
struct Pass<'a> {
    contents: &'a Contents,
    reading: &'a Reading,
    lent: &'a Lent,
    redo: Option<&'a Redo>,
    expr: Expr,
    options: Options,
    ground: Ground,
    told: Instant,
}

impl Contents {
    /// The reading thread of a reading on show.
    pub(super) fn read(&self, reading: &Reading, lent: &Lent) {
        let ended = self.read_on(reading, lent, None);
        let mut state = reading.state.lock();
        state.running = false;
        match ended {
            Ok(done) => state.done = done,
            Err(error) => state.failed = Some(error),
        }
        drop(state);
        reading.grew.notify_all();
        // Told once more at the end: whether it is a floor has changed.
        self.told.fetch_add(1, Ordering::Relaxed);
        (lent.touched)();
    }

    /// `old` read again as `new` once `wait` is over; `new` takes its place
    /// unless another reading did first.
    pub(super) fn redo(
        &self,
        old: &Arc<Reading>,
        new: Arc<Reading>,
        from: Redo,
        lent: &Lent,
        wait: Duration,
    ) {
        let start = Instant::now() + wait;
        while !new.budget.exhausted() && Instant::now() < start {
            std::thread::sleep((start - Instant::now()).min(Duration::from_millis(100)));
        }
        let began = Instant::now();
        let ended = if new.budget.exhausted() {
            Ok(false)
        } else {
            self.read_on(&new, lent, Some(&from))
        };
        drop(from);
        *self.last_redo.lock() = Some((Instant::now(), began.elapsed()));
        let read = {
            let mut state = new.state.lock();
            match ended {
                Ok(done) => state.done = done,
                Err(error) => state.failed = Some(error),
            }
            state.failed.is_none()
        };
        let taken = {
            let mut current = self.current.lock();
            let mut next = self.next.lock();
            let mine = next.as_ref().is_some_and(|(n, _)| Arc::ptr_eq(n, &new));
            if mine {
                *next = None;
            }
            let ours = current.as_ref().is_some_and(|c| Arc::ptr_eq(c, old));
            let taken = mine && ours && read && !new.budget.exhausted();
            if taken {
                new.shown.store(true, Ordering::Relaxed);
                old.budget.stop();
                *current = Some(Arc::clone(&new));
            }
            taken
        };
        // Only now: a page waiting on it then finds it in its place.
        new.state.lock().running = false;
        new.grew.notify_all();
        if taken {
            self.told.fetch_add(1, Ordering::Relaxed);
            (lent.touched)();
        }
    }

    /// `Ok(true)` when every candidate was read.
    fn read_on(&self, reading: &Reading, lent: &Lent, redo: Option<&Redo>) -> Result<bool> {
        let expr = Expr::from_clauses(
            &reading.plan.must,
            &reading.plan.forbid,
            scour_grep::Letters {
                exact_case: false,
                exact_accents: reading.plan.rest.exact_accents,
            },
            scour_core::mistakes_allowed,
        )
        .map_err(|e| Error::QuerySyntax {
            at: 0,
            expected: e.to_string(),
        })?;
        let mut pass = Pass {
            contents: self,
            reading,
            lent,
            redo,
            expr,
            options: Options {
                hits_per_file: FOUND_PER_FILE,
                max_size: lent.max_size,
                ..Options::default()
            },
            ground: Ground::probe(lent.roots.iter().map(|r| scour_core::path::to_path(r))),
            told: Instant::now(),
        };
        let zip_mode = reading.plan.rest.in_zip_mode();
        if zip_mode.is_some() && !pass.zips()? {
            return Ok(false);
        }
        if zip_mode != Some(true) && !pass.disk(zip_mode == Some(false))? {
            return Ok(false);
        }
        Ok(true)
    }
}

impl Pass<'_> {
    /// The `.zip` members the query names. False when it stopped short.
    fn zips(&mut self) -> Result<bool> {
        let existing = self.reading.state.lock().zip_candidates.clone();
        let candidates = match existing {
            Some(list) => list,
            None => {
                let built = crate::zips::zip_candidates(
                    self.lent.index.as_ref(),
                    &self.ground,
                    &self.lent.zips,
                    &self.reading.plan.rest,
                    self.reading.sort,
                    self.reading.descending,
                )?;
                self.reading.state.lock().zip_candidates = Some(built.clone());
                built
            }
        };
        loop {
            let zip_at = self.reading.state.lock().zip_at;
            if zip_at >= candidates.len() {
                return Ok(true);
            }
            let step = if zip_at == 0 { FIRST as usize } else { 512 };
            let slice = &candidates[zip_at..(zip_at + step).min(candidates.len())];
            let rows: Vec<&Hit> = slice.iter().map(|c| &c.hit).collect();
            let sorted = self.sort_out(Leg::Zip, &rows);
            if sorted.cut == 0 {
                return Ok(false);
            }
            let settled = self.settle_zips(&slice[..sorted.cut], &rows, sorted);
            let short = settled.read < slice.len();
            self.keep(Leg::Zip, settled, |row| slice[row].hit.clone(), false);
            if short {
                return Ok(false);
            }
        }
    }

    /// The files on disk the query names, in pages that widen. `merged`: the
    /// rows go among `.zip` members already found, in order.
    fn disk(&mut self, merged: bool) -> Result<bool> {
        let mut rest = self.reading.plan.rest.without_in_zip();
        rest.groups.push(Group {
            alts: vec![(true, Match::Ext(vec!["zip".into()]))],
        });
        let mut width = FIRST;
        loop {
            let at = self.reading.state.lock().at;
            let found = self.lent.index.search(&SearchRequest {
                query: rest.clone(),
                sort: self.reading.sort,
                descending: self.reading.descending,
                page: Page {
                    offset: at,
                    limit: width,
                    count_cap: 1,
                },
            })?;
            for batch in found.hits.chunks(BATCH) {
                let rows: Vec<&Hit> = batch.iter().collect();
                let sorted = self.sort_out(Leg::Disk, &rows);
                if sorted.cut == 0 {
                    return Ok(false);
                }
                let settled = self.settle_disk(&rows[..sorted.cut], sorted);
                let short = settled.read < batch.len();
                self.keep(Leg::Disk, settled, |row| batch[row].clone(), merged);
                if short {
                    return Ok(false);
                }
            }
            if (found.hits.len() as u32) < width {
                return Ok(true);
            }
            width = (width * 8).min(WIDEST);
        }
    }

    fn sort_out(&self, leg: Leg, rows: &[&Hit]) -> Sorted {
        let mut sorted = Sorted {
            known: vec![None; rows.len()],
            keys: Vec::new(),
            fresh: vec![false; rows.len()],
            cut: 0,
        };
        if let Some(redo) = self.redo {
            sorted.keys = rows.iter().map(|hit| key(hit)).collect();
            for (i, hit) in rows.iter().enumerate() {
                sorted.known[i] = redo.memo.get(sorted.keys[i]);
                sorted.fresh[i] = sorted.known[i].is_none() && hit.meta.mtime >= redo.since - 1;
            }
        }
        sorted.cut = self.allowed(leg, &sorted.fresh);
        sorted
    }

    /// How many rows from the front may be walked: every one while somebody
    /// wants more, else those within the earlier reading's reach.
    fn allowed(&self, leg: Leg, fresh: &[bool]) -> usize {
        let state = self.reading.state.lock();
        if self.reading.budget.exhausted() {
            return 0;
        }
        let until = state.until.is_some_and(|until| Instant::now() < until);
        if state.hits.len() < state.want && until {
            return fresh.len();
        }
        let Some(redo) = self.redo else {
            return 0;
        };
        let Some((disk, zip)) = redo.reach else {
            return fresh.len();
        };
        let (at, seen, reach) = match leg {
            Leg::Disk => (state.at as usize, state.fresh, disk as usize),
            Leg::Zip => (state.zip_at, state.zip_fresh, zip),
        };
        within(at.saturating_sub(seen), reach, fresh)
    }

    /// The files of a batch an earlier reading does not know, read.
    fn settle_disk(&self, rows: &[&Hit], sorted: Sorted) -> Settled {
        let read_at = now_secs();
        let options = Options {
            // Past the first batch nobody is waiting on this: it gives way.
            quiet: self.reading.state.lock().scanned > 0,
            ..self.options.clone()
        };
        let unknown = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| sorted.known[*i].is_none())
            .map(|(i, hit)| (i, *hit));
        let (places, files) = crate::grep::files_of(unknown);
        let outcomes = self.expr.scan(
            &options,
            &self.ground,
            self.lent.enter.clone(),
            self.lent.texts.clone(),
            &files,
            &self.reading.budget,
        );
        let mut verdicts = sorted.known.clone();
        let mut unreadable = vec![false; rows.len()];
        let mut settled = rows.len();
        for (k, outcome) in outcomes.into_iter().enumerate() {
            let row = places[k] as usize;
            verdicts[row] = match outcome {
                Outcome::Clean => Some(Verdict::Clean),
                Outcome::Skipped(why) => Some(Verdict::Skipped(why)),
                Outcome::Found { hits, .. } => Some(Verdict::Found(lines(hits))),
                Outcome::Unreadable(_) => {
                    unreadable[row] = true;
                    None
                }
                Outcome::NotReached => {
                    settled = settled.min(row);
                    None
                }
            };
        }
        conclude(rows, verdicts, &sorted, &unreadable, settled, read_at)
    }

    /// The `.zip` members of a batch an earlier reading does not know, read.
    /// A member passed over is not told apart from one without the words.
    fn settle_zips(&self, slice: &[Candidate], rows: &[&Hit], sorted: Sorted) -> Settled {
        let read_at = now_secs();
        let options = Options {
            quiet: self.reading.state.lock().scanned > 0,
            ..self.options.clone()
        };
        let unknown: Vec<usize> = (0..slice.len())
            .filter(|&i| sorted.known[i].is_none())
            .collect();
        let picked: Vec<Candidate> = unknown.iter().map(|&i| slice[i].clone()).collect();
        let (read, holding) = scour_zipcache::scan_candidates(
            &self.expr,
            &options,
            &self.ground,
            self.lent.enter.clone(),
            self.lent.texts.clone(),
            &self.reading.budget,
            &picked,
        );
        let mut verdicts = sorted.known.clone();
        for &i in &unknown[..read] {
            verdicts[i] = Some(Verdict::Clean);
        }
        for (k, hits) in holding {
            verdicts[unknown[k]] = Some(Verdict::Found(lines(hits)));
        }
        let settled = unknown.get(read).copied().unwrap_or(slice.len());
        let none = vec![false; slice.len()];
        conclude(
            &rows[..slice.len()],
            verdicts,
            &sorted,
            &none,
            settled,
            read_at,
        )
    }

    /// A settled batch into the reading: its rows, its counts, what it learnt.
    fn keep(&mut self, leg: Leg, mut settled: Settled, row: impl Fn(usize) -> Hit, merged: bool) {
        let mut state = self.reading.state.lock();
        match leg {
            Leg::Disk => {
                state.at = state.at.saturating_add(settled.read as u32);
                state.fresh += settled.fresh;
            }
            Leg::Zip => {
                state.zip_at += settled.read;
                state.zip_fresh += settled.fresh;
            }
        }
        state.scanned += settled.read as u64;
        state.unread += settled.unread;
        state.learnt.append(&mut settled.learnt);
        let grew = !settled.rows.is_empty();
        state
            .hits
            .extend(settled.rows.into_iter().map(|(at, found)| {
                let mut hit = row(at);
                hit.found = found;
                hit
            }));
        if grew && merged {
            let (sort, descending) = (self.reading.sort, self.reading.descending);
            state
                .hits
                .sort_by(|a, b| scour_zipcache::compare_hits(a, b, sort, descending));
        }
        drop(state);
        self.reading.grew.notify_all();
        self.tell(grew);
    }

    /// Moves the revision so a waiting face asks again — not for a reading
    /// done again, which is told once, when it takes its place.
    fn tell(&mut self, grew: bool) {
        if !self.reading.shown.load(Ordering::Relaxed) {
            return;
        }
        if self.told.elapsed() >= if grew { TOLD_EVERY } else { TOLD_EVERY * 4 } {
            self.told = Instant::now();
            self.contents.told.fetch_add(1, Ordering::Relaxed);
            (self.lent.touched)();
        }
    }
}

/// The verdicts of a batch's first `settled` rows, as rows, counts and what
/// is learnt. A row without one is a folder, a link or a file read twice.
fn conclude(
    rows: &[&Hit],
    verdicts: Vec<Option<Verdict>>,
    sorted: &Sorted,
    unreadable: &[bool],
    settled: usize,
    read_at: i64,
) -> Settled {
    let mut out = Settled {
        read: settled,
        ..Settled::default()
    };
    for (row, verdict) in verdicts.into_iter().enumerate().take(settled) {
        out.fresh += usize::from(sorted.fresh[row]);
        if unreadable[row] {
            out.unread.unreadable += 1;
        }
        let Some(verdict) = verdict else {
            continue;
        };
        if sorted.known[row].is_some() {
            out.learnt.keep(sorted.keys[row], &verdict);
        } else {
            out.learnt.note(rows[row], read_at, &verdict);
        }
        match verdict {
            Verdict::Clean => {}
            Verdict::Skipped(why) => tally(&mut out.unread, why),
            Verdict::Found(found) => out.rows.push((row, found)),
        }
    }
    out
}

/// How many of these rows lie within the earlier reading's reach, `walked`
/// of its rows behind: a row new to it is taken wherever it is, and walks
/// nothing.
fn within(mut walked: usize, reach: usize, fresh: &[bool]) -> usize {
    for (i, &new) in fresh.iter().enumerate() {
        if !new {
            if walked >= reach {
                return i;
            }
            walked += 1;
        }
    }
    fresh.len()
}

fn lines(hits: Vec<scour_grep::Hit>) -> Vec<FoundLine> {
    hits.into_iter()
        .take(FOUND_PER_FILE)
        .map(|h| FoundLine {
            line: h.line,
            text: h.text,
            at: h.at,
            marks: h.marks,
        })
        .collect()
}

fn tally(unread: &mut Unread, why: Skip) {
    match why {
        Skip::TooBig => unread.too_big += 1,
        Skip::Binary => unread.binary += 1,
        Skip::NotAFile => {}
        Skip::HeaderOnly => unread.media += 1,
        Skip::NoReader => unread.no_reader += 1,
        Skip::Locked => unread.locked += 1,
        Skip::Offline => unread.offline += 1,
        Skip::NoText => unread.no_text += 1,
        Skip::Broken => unread.broken += 1,
    }
}

#[cfg(test)]
mod tests {
    use super::within;

    #[test]
    fn a_reading_done_again_walks_as_far_as_the_one_before_and_no_further() {
        let (old, new) = (false, true);
        assert_eq!(within(0, 3, &[old, old, old, old]), 3);
        // A file changed since moved in among them: it does not count.
        assert_eq!(within(0, 3, &[old, new, old, old, old]), 4);
        // Taken past the reach too, where its change put it.
        assert_eq!(within(3, 3, &[new, new, old]), 2);
        assert_eq!(within(1, 3, &[old, old]), 2);
        assert_eq!(within(5, 3, &[old]), 0);
    }
}
