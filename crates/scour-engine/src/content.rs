//! `content:` in a query. The index holds no contents, so the rest of the
//! query names the candidates and their files are read, in the order asked
//! for, on a thread of their own; a page is what has been found so far, and
//! the revision moves when there is more — a waiting face asks again.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use scour_core::{
    Ast, Error, FoundLine, Hit, Index, Match, Page, ReadingStage, Result, SearchRequest,
    SearchResponse, SortKey,
};
use scour_grep::{Budget, Enter, Expr, Ground, Options, Outcome, Texts};

/// How long a page waits for its rows before answering with what there is.
const WAIT: Duration = Duration::from_millis(300);
/// How long the reading goes on for rows nobody has asked to see yet. Asking
/// for a later page, or the query again after another, allows as long again.
const GRANT: Duration = Duration::from_secs(15);
/// How long it goes on when somebody says to go on, and for every row kept.
const SAID: Duration = Duration::from_secs(60);
/// Rows wanted by a query that has only been counted.
const AT_FIRST: usize = 200;
/// Kept at most: a hundred bytes a row, and nobody scrolls this far.
const KEPT: usize = 100_000;
/// A reading older than this is begun again once the index has moved.
const STALE: Duration = Duration::from_secs(300);
/// The revision moves at most this often while rows arrive.
const TOLD_EVERY: Duration = Duration::from_millis(250);
const FIRST: u32 = 64;
const WIDEST: u32 = 65_536;
const BATCH: usize = 2048;

/// The texts files must hold (or must not hold), and the query left without them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    must: Vec<Vec<String>>,
    forbid: Vec<String>,
    rest: Ast,
}

/// None unless the query has at least one `content:` clause and is not an
/// unscoped lone `!content:x` or mixed `name | content:x`.
pub(crate) fn plan(ast: &Ast) -> Option<Plan> {
    let mut plan = Plan {
        must: Vec::new(),
        forbid: Vec::new(),
        rest: Ast {
            groups: Vec::new(),
            exact_accents: ast.exact_accents,
            strict_typos: ast.strict_typos,
        },
    };
    for group in &ast.groups {
        match group.alts.as_slice() {
            [(true, Match::ContentContains(text))] => {
                for piece in text
                    .split([';', '|'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    plan.forbid.push(piece.to_owned());
                }
            }
            alts if alts
                .iter()
                .all(|(neg, m)| !*neg && matches!(m, Match::ContentContains(_)))
                && !alts.is_empty() =>
            {
                let mut clause = Vec::new();
                for (_, m) in alts {
                    if let Match::ContentContains(text) = m {
                        for piece in text
                            .split([';', '|'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            clause.push(piece.to_owned());
                        }
                    }
                }
                if !clause.is_empty() {
                    plan.must.push(clause);
                }
            }
            alts if alts
                .iter()
                .any(|(_, m)| matches!(m, Match::ContentContains(_))) =>
            {
                return None;
            }
            _ => plan.rest.groups.push(group.clone()),
        }
    }
    let has_content = !plan.must.is_empty() || !plan.forbid.is_empty();
    let bounded = !plan.must.is_empty() || !plan.rest.groups.is_empty();
    (has_content && bounded).then_some(plan)
}

/// The query without its `content:` terms, for a question the reading does
/// not answer — what kinds the candidates are — rather than an error.
pub(crate) fn without(ast: Ast) -> Ast {
    plan(&ast).map_or(ast, |plan| plan.rest)
}

/// What the engine lends a reading.
pub(crate) struct Lent {
    pub index: Arc<dyn Index>,
    pub zips: Arc<scour_zipcache::ZipCache>,
    pub roots: Vec<String>,
    pub enter: Option<Enter>,
    pub texts: Option<Arc<dyn Texts>>,
    /// The largest file read for its words.
    pub max_size: u64,
    /// Says a repeated search would now answer differently.
    pub touched: Arc<dyn Fn() + Send + Sync>,
    /// The engine's revision, as it stands.
    pub revision: u64,
}

/// The one reading kept: the query asked for last.
#[derive(Default)]
pub(crate) struct Contents {
    current: Mutex<Option<Arc<Reading>>>,
    /// How often a reading moved the revision, which is not the index moving.
    told: AtomicU64,
}

impl std::fmt::Debug for Contents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Contents")
    }
}

struct Reading {
    ast: Ast,
    plan: Plan,
    sort: SortKey,
    descending: bool,
    began: Instant,
    /// The index's own revision when this began.
    index_at: u64,
    budget: Budget,
    state: Mutex<State>,
    grew: Condvar,
}

#[derive(Default)]
struct State {
    hits: Vec<Hit>,
    /// Disk candidates already read.
    at: u32,
    /// Cached `.zip` member candidates and how many have been read.
    zip_candidates: Option<Vec<scour_zipcache::Candidate>>,
    zip_at: usize,
    scanned: u64,
    /// Every candidate was read.
    done: bool,
    failed: Option<Error>,
    /// Rows somebody asked for, and until when to go on reading for them.
    want: usize,
    until: Option<Instant>,
    running: bool,
}

impl Contents {
    /// One page of a query with `content:` in it: what the reading has found
    /// of it so far, after waiting a moment for the reading to get there.
    pub(crate) fn page(
        self: &Arc<Self>,
        lent: Lent,
        ast: Ast,
        plan: Plan,
        sort: SortKey,
        descending: bool,
        page: Page,
    ) -> Result<SearchResponse> {
        let index_now = lent
            .revision
            .wrapping_sub(self.told.load(Ordering::Relaxed));
        let reading = {
            let mut current = self.current.lock();
            let kept = current.as_ref().filter(|r| {
                let stale =
                    r.index_at != index_now && r.began.elapsed() > STALE && !r.state.lock().running;
                // A count has no order: it is answered by whatever reading there is.
                let ordered = page.limit == 0 || (r.sort == sort && r.descending == descending);
                r.ast == ast && ordered && !stale
            });
            match kept {
                Some(reading) => Arc::clone(reading),
                None => {
                    if let Some(old) = current.take() {
                        old.budget.stop();
                    }
                    let reading = Arc::new(Reading {
                        ast,
                        plan,
                        sort,
                        descending,
                        began: Instant::now(),
                        index_at: index_now,
                        budget: Budget::unlimited(),
                        state: Mutex::new(State::default()),
                        grew: Condvar::new(),
                    });
                    *current = Some(Arc::clone(&reading));
                    reading
                }
            }
        };
        let need = page.offset as usize + page.limit as usize;
        // A page ahead of the one shown; a count asks for none and gets a first one.
        let want = (need + page.limit as usize).clamp(AT_FIRST, KEPT);
        let mut state = reading.state.lock();
        if want > state.want {
            (state.want, state.until) = (want, Some(Instant::now() + GRANT));
        }
        let open = state.until.is_some_and(|until| Instant::now() < until);
        let idle = !state.running && !state.done && state.failed.is_none();
        if idle && open && state.hits.len() < state.want {
            state.running = true;
            let (this, reading) = (Arc::clone(self), Arc::clone(&reading));
            std::thread::Builder::new()
                .name("scour-content".into())
                .spawn(move || this.read(&reading, &lent))
                .map_err(|e| Error::unsupported(format!("reading files: {e}")))?;
        }
        let deadline = Instant::now() + WAIT;
        // A count waits for the reading itself: there is no row to wait for.
        while state.running && (state.hits.len() < need || page.limit == 0) {
            if reading.grew.wait_until(&mut state, deadline).timed_out() {
                break;
            }
        }
        if let Some(error) = &state.failed {
            return Err(error.clone());
        }
        let from = (page.offset as usize).min(state.hits.len());
        let to = need.min(state.hits.len());
        Ok(SearchResponse {
            hits: state.hits[from..to].to_vec(),
            total: state.hits.len() as u64,
            // A floor until every candidate is read.
            capped: !state.done,
            rows_visited: state.scanned,
            rows_built: (to - from) as u64,
            reading: Some(scour_core::Reading {
                files: state.scanned,
                stage: if state.running {
                    ReadingStage::Running
                } else if state.done {
                    ReadingStage::Done
                } else {
                    ReadingStage::Paused
                },
            }),
            ..SearchResponse::default()
        })
    }

    /// The rows the reading of this query has found so far, in its order;
    /// None when no reading is of it.
    pub(crate) fn rows(&self, ast: &Ast) -> Option<Vec<Hit>> {
        let current = self.current.lock();
        let reading = current.as_ref().filter(|r| r.ast == *ast)?;
        let hits = reading.state.lock().hits.clone();
        Some(hits)
    }

    /// How many files of this query the reading has found, and whether that
    /// is a floor. Nothing yet, and a floor, when it is not the query read.
    pub(crate) fn found(&self, ast: &Ast) -> (u64, bool) {
        let current = self.current.lock();
        match current.as_ref().filter(|r| r.ast == *ast) {
            Some(reading) => {
                let state = reading.state.lock();
                (state.hits.len() as u64, !state.done)
            }
            None => (0, true),
        }
    }

    /// Read on from where the reading stopped, or forget it and begin again.
    /// Nothing is read here: the next page asked for does that. False when
    /// there is no reading to speak of.
    pub(crate) fn again(&self, from_start: bool) -> bool {
        let mut current = self.current.lock();
        let Some(reading) = current.as_ref() else {
            return false;
        };
        if from_start {
            reading.budget.stop();
            *current = None;
        } else {
            let mut state = reading.state.lock();
            (state.want, state.until) = (KEPT, Some(Instant::now() + SAID));
        }
        // The revision is about to move, and not because the index did.
        self.told.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// The reading thread: candidates a page at a time, in the order asked
    /// for, until enough is found, the time allowed is up, or another query
    /// takes its place.
    fn read(&self, reading: &Reading, lent: &Lent) {
        let ended = self.read_on(reading, lent);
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

    /// `Ok(true)` when every candidate was read.
    fn read_on(&self, reading: &Reading, lent: &Lent) -> Result<bool> {
        let ground = Ground::probe(lent.roots.iter().map(|r| scour_core::path::to_path(r)));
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
        let mut options = Options {
            hits_per_file: FOUND_PER_FILE,
            max_size: lent.max_size,
            ..Options::default()
        };
        let zip_mode = reading.plan.rest.in_zip_mode();
        let mut disk_rest = reading.plan.rest.without_in_zip();
        disk_rest.groups.push(scour_core::Group {
            alts: vec![(true, Match::Ext(vec!["zip".into()]))],
        });
        let (mut width, mut told) = (FIRST, Instant::now());

        if zip_mode.is_some() {
            let candidates = {
                let existing = reading.state.lock().zip_candidates.clone();
                match existing {
                    Some(list) => list,
                    None => {
                        let built = crate::zips::zip_candidates(
                            lent.index.as_ref(),
                            &ground,
                            &lent.zips,
                            &reading.plan.rest,
                            reading.sort,
                            reading.descending,
                        )?;
                        reading.state.lock().zip_candidates = Some(built.clone());
                        built
                    }
                }
            };
            loop {
                let zip_at = reading.state.lock().zip_at;
                if zip_at >= candidates.len() {
                    break;
                }
                if !self.wanted(reading) {
                    return Ok(false);
                }
                let step = if zip_at == 0 { FIRST as usize } else { 512 };
                let end = (zip_at + step).min(candidates.len());
                let slice = &candidates[zip_at..end];
                options.quiet = reading.state.lock().scanned > 0;
                let (read, holding) = scour_zipcache::scan_candidates(
                    &expr,
                    &options,
                    &ground,
                    lent.enter.clone(),
                    lent.texts.clone(),
                    &reading.budget,
                    slice,
                );
                let mut state = reading.state.lock();
                state.zip_at = state.zip_at.saturating_add(read);
                state.scanned += read as u64;
                let grew = !holding.is_empty();
                state.hits.extend(holding.into_iter().map(|(row, hits)| {
                    let mut hit = slice[row].hit.clone();
                    hit.found = hits
                        .into_iter()
                        .map(|h| FoundLine {
                            line: h.line,
                            text: h.text,
                            at: h.at,
                            marks: h.marks,
                        })
                        .collect();
                    hit
                }));
                drop(state);
                reading.grew.notify_all();
                if told.elapsed() >= if grew { TOLD_EVERY } else { TOLD_EVERY * 4 } {
                    told = Instant::now();
                    self.told.fetch_add(1, Ordering::Relaxed);
                    (lent.touched)();
                }
                if read < slice.len() {
                    return Ok(false);
                }
            }
        }

        if zip_mode != Some(true) {
            loop {
                let at = reading.state.lock().at;
                let found = lent.index.search(&SearchRequest {
                    query: disk_rest.clone(),
                    sort: reading.sort,
                    descending: reading.descending,
                    page: Page {
                        offset: at,
                        limit: width,
                        count_cap: 1,
                    },
                })?;
                for batch in found.hits.chunks(BATCH) {
                    if !self.wanted(reading) {
                        return Ok(false);
                    }
                    // Past the first batch nobody is waiting on this: it gives way.
                    options.quiet = reading.state.lock().scanned > 0;
                    let (read, holding) = holding(
                        &expr,
                        &options,
                        &ground,
                        lent.enter.clone(),
                        lent.texts.clone(),
                        &reading.budget,
                        batch,
                    );
                    let mut state = reading.state.lock();
                    state.at = state.at.saturating_add(read as u32);
                    state.scanned += read as u64;
                    let grew = !holding.is_empty();
                    state.hits.extend(holding.into_iter().map(|(row, found)| {
                        let mut hit = batch[row].clone();
                        hit.found = found;
                        hit
                    }));
                    if grew && zip_mode == Some(false) {
                        state.hits.sort_by(|a, b| {
                            scour_zipcache::compare_hits(a, b, reading.sort, reading.descending)
                        });
                    }
                    drop(state);
                    reading.grew.notify_all();
                    if told.elapsed() >= if grew { TOLD_EVERY } else { TOLD_EVERY * 4 } {
                        told = Instant::now();
                        self.told.fetch_add(1, Ordering::Relaxed);
                        (lent.touched)();
                    }
                    if read < batch.len() {
                        return Ok(false);
                    }
                }
                if (found.hits.len() as u32) < width {
                    break;
                }
                width = (width * 8).min(WIDEST);
            }
        }
        Ok(true)
    }

    /// Is there still somebody this reading is for?
    fn wanted(&self, reading: &Reading) -> bool {
        let state = reading.state.lock();
        !reading.budget.exhausted()
            && state.hits.len() < state.want
            && state.until.is_some_and(|until| Instant::now() < until)
    }
}

/// The rows of `batch` whose files hold every needle, in order, each with
/// where it holds them, and how many rows from the front were settled — all of
/// them unless the reading stopped.
#[allow(clippy::too_many_arguments)]
fn holding(
    expr: &Expr,
    options: &Options,
    ground: &Ground,
    enter: Option<Enter>,
    texts: Option<Arc<dyn Texts>>,
    budget: &Budget,
    batch: &[Hit],
) -> (usize, Vec<(usize, Vec<FoundLine>)>) {
    let (places, files) = crate::grep::files_of(batch);
    let mut settled = batch.len();
    let outcomes = expr.scan(options, ground, enter, texts, &files, budget);
    let mut rows = Vec::new();
    for (k, outcome) in outcomes.into_iter().enumerate() {
        match outcome {
            Outcome::Found { hits, .. } => {
                let mut found: Vec<FoundLine> = hits
                    .into_iter()
                    .map(|h| FoundLine {
                        line: h.line,
                        text: h.text,
                        at: h.at,
                        marks: h.marks,
                    })
                    .collect();
                found.truncate(FOUND_PER_FILE);
                rows.push((places[k] as usize, found));
            }
            Outcome::NotReached => settled = settled.min(places[k] as usize),
            _ => {}
        }
    }
    rows.retain(|(row, _)| *row < settled);
    (settled, rows)
}

/// Places a file's row carries: enough for a line under it in a list and a
/// handful in a preview, few enough that a page of them stays small.
const FOUND_PER_FILE: usize = 3;

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::Group;

    fn group(alts: Vec<(bool, Match)>) -> Group {
        Group { alts }
    }

    #[test]
    fn a_content_term_is_taken_out_only_when_it_stands_alone() {
        let name = group(vec![(false, Match::NameContains("a".into()))]);
        let content = |negated| (negated, Match::ContentContains("x".into()));
        let ast = |groups| Ast {
            groups,
            ..Ast::default()
        };
        let both = plan(&ast(vec![name.clone(), group(vec![content(false)])])).expect("a plan");
        assert_eq!(both.must, vec![vec!["x".to_string()]]);
        assert!(both.forbid.is_empty());
        assert_eq!(both.rest, ast(vec![name.clone()]));
        let scoped_not =
            plan(&ast(vec![name.clone(), group(vec![content(true)])])).expect("scoped !content");
        assert!(scoped_not.must.is_empty());
        assert_eq!(scoped_not.forbid, ["x"]);
        assert_eq!(plan(&ast(vec![name.clone()])), None);
        assert_eq!(plan(&ast(vec![group(vec![content(true)])])), None);
        let either = group(vec![
            (false, Match::NameContains("a".into())),
            content(false),
        ]);
        assert_eq!(plan(&ast(vec![either.clone()])), None);
        // Left as it was, so the index still says it cannot.
        assert_eq!(without(ast(vec![either.clone()])), ast(vec![either]));
    }
}
