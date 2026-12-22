//! `content:` in a query: the rest of it names the candidates, read in the
//! order asked for on a thread of their own; a page is what has been found so
//! far, and the revision moves when there is more. Once the index moves under
//! a reading it is done again to one side, opening only the files that changed.

mod memo;
mod read;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use scour_core::{
    Ast, Error, Hit, Index, Match, Page, ReadingStage, Result, SearchResponse, SortKey, Unread,
};
use scour_grep::{Budget, Enter, Texts};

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
/// Verdicts older than this are not carried into a reading done again, so a
/// change the index never saw is read in the end.
const STALE: Duration = Duration::from_secs(300);
/// Between two readings done again: this, or twenty times what the last took.
const REDO_GAP: Duration = Duration::from_secs(1);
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
            everywhere: ast.everywhere,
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
#[derive(Clone)]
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
    /// The current reading being done again over the moved index, and when
    /// it begins. Locked after `current`, before any reading's state.
    next: Mutex<Option<(Arc<Reading>, Instant)>>,
    /// When the last of those ended, and what it took.
    last_redo: Mutex<Option<(Instant, Duration)>>,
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
    /// Unix seconds when this began.
    began_at: i64,
    /// The index's own revision when this began.
    index_at: u64,
    budget: Budget,
    /// Pages are answered from it: false for a reading done again until it
    /// takes the old one's place.
    shown: AtomicBool,
    /// When the oldest verdict it carries was reached.
    learnt_since: Instant,
    state: Mutex<State>,
    grew: Condvar,
}

#[derive(Default)]
struct State {
    hits: Vec<Hit>,
    /// Disk candidates already read, and how many of them were new to the
    /// reading this one does again.
    at: u32,
    fresh: usize,
    /// Cached `.zip` member candidates, how many have been read, how many new.
    zip_candidates: Option<Vec<scour_zipcache::Candidate>>,
    zip_at: usize,
    zip_fresh: usize,
    scanned: u64,
    unread: Unread,
    learnt: memo::Learnt,
    /// Every candidate was read.
    done: bool,
    failed: Option<Error>,
    /// Rows somebody asked for, and until when to go on reading for them.
    want: usize,
    until: Option<Instant>,
    running: bool,
}

impl Reading {
    fn new(ast: Ast, plan: Plan, sort: SortKey, descending: bool, index_at: u64) -> Reading {
        Reading {
            ast,
            plan,
            sort,
            descending,
            began_at: read::now_secs(),
            index_at,
            budget: Budget::unlimited(),
            shown: AtomicBool::new(true),
            learnt_since: Instant::now(),
            state: Mutex::new(State::default()),
            grew: Condvar::new(),
        }
    }

    /// The same query read again over the index at `index_at`, starting from
    /// what this one learnt, out of sight until it is through.
    fn again(&self, state: &mut State, index_at: u64) -> (Reading, read::Redo) {
        let trusted = self.learnt_since.elapsed() < STALE;
        let learnt = std::mem::take(&mut state.learnt);
        let redo = read::Redo {
            memo: if trusted {
                memo::Memo::of(learnt, &state.hits)
            } else {
                memo::Memo::default()
            },
            reach: (!state.done).then_some((state.at, state.zip_at)),
            since: self.began_at,
        };
        let mut new = Reading::new(
            self.ast.clone(),
            self.plan.clone(),
            self.sort,
            self.descending,
            index_at,
        );
        new.shown = AtomicBool::new(false);
        if trusted {
            new.learnt_since = self.learnt_since;
        }
        let fresh = new.state.get_mut();
        (fresh.want, fresh.until, fresh.running) = (state.want, state.until, true);
        (new, redo)
    }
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
        let mut reading = self.reading_for(ast, plan, sort, descending, page, index_now);
        if let Some(redone) = self.redo_if_moved(&reading, &lent, index_now) {
            reading = redone;
        }
        let need = page.offset as usize + page.limit as usize;
        // A page ahead of the one shown; a count asks for none and gets a first one.
        let want = (need + page.limit as usize).clamp(AT_FIRST, KEPT);
        let start = {
            let mut state = reading.state.lock();
            if want > state.want {
                (state.want, state.until) = (want, Some(Instant::now() + GRANT));
            }
            let open = state.until.is_some_and(|until| Instant::now() < until);
            let idle = !state.running && !state.done && state.failed.is_none();
            let start = idle && open && state.hits.len() < state.want;
            state.running |= start;
            start
        };
        if start {
            // One writer at a time: the reading done again starts over later.
            self.drop_redo();
            let (this, reading) = (Arc::clone(self), Arc::clone(&reading));
            std::thread::Builder::new()
                .name("scour-content".into())
                .spawn(move || this.read(&reading, &lent))
                .map_err(|e| Error::unsupported(format!("reading files: {e}")))?;
        }
        let mut state = reading.state.lock();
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
                unread: state.unread,
            }),
            ..SearchResponse::default()
        })
    }

    /// The reading of this query in this order, kept or begun.
    fn reading_for(
        &self,
        ast: Ast,
        plan: Plan,
        sort: SortKey,
        descending: bool,
        page: Page,
        index_now: u64,
    ) -> Arc<Reading> {
        let mut current = self.current.lock();
        let kept = current.as_ref().filter(|r| {
            // A count has no order: it is answered by whatever reading there is.
            let ordered = page.limit == 0 || (r.sort == sort && r.descending == descending);
            r.ast == ast && ordered
        });
        if let Some(reading) = kept {
            return Arc::clone(reading);
        }
        if let Some(old) = current.take() {
            old.budget.stop();
        }
        self.drop_redo();
        let reading = Arc::new(Reading::new(ast, plan, sort, descending, index_now));
        *current = Some(Arc::clone(&reading));
        reading
    }

    /// When the index has moved under `reading`, it is done again to one side;
    /// a page waits a moment for that, as it waits for rows. The reading that
    /// took its place, if one did in that moment.
    fn redo_if_moved(
        self: &Arc<Self>,
        reading: &Arc<Reading>,
        lent: &Lent,
        index_now: u64,
    ) -> Option<Arc<Reading>> {
        if reading.index_at == index_now {
            return None;
        }
        let (redo, starts) = {
            let mut next = self.next.lock();
            match next.as_ref() {
                Some((redo, starts)) => (Arc::clone(redo), *starts),
                None => {
                    let mut state = reading.state.lock();
                    let settled = state.at > 0 || state.zip_at > 0 || state.done;
                    if state.running || state.failed.is_some() || !settled {
                        return None;
                    }
                    let (redo, from) = reading.again(&mut state, index_now);
                    drop(state);
                    let (redo, wait) = (Arc::new(redo), self.redo_wait());
                    let starts = Instant::now() + wait;
                    let (this, old, new, lent) = (
                        Arc::clone(self),
                        Arc::clone(reading),
                        Arc::clone(&redo),
                        lent.clone(),
                    );
                    let spawned = std::thread::Builder::new()
                        .name("scour-content".into())
                        .spawn(move || this.redo(&old, new, from, &lent, wait));
                    if spawned.is_err() {
                        return None;
                    }
                    *next = Some((Arc::clone(&redo), starts));
                    (redo, starts)
                }
            }
        };
        if starts > Instant::now() {
            return None;
        }
        let deadline = Instant::now() + WAIT;
        let mut state = redo.state.lock();
        while state.running {
            if redo.grew.wait_until(&mut state, deadline).timed_out() {
                break;
            }
        }
        drop(state);
        let current = self.current.lock();
        current.as_ref().filter(|c| Arc::ptr_eq(c, &redo)).cloned()
    }

    /// How long the next reading done again waits before it begins.
    fn redo_wait(&self) -> Duration {
        self.last_redo
            .lock()
            .map_or(Duration::ZERO, |(ended, took)| {
                REDO_GAP.max(took * 20).saturating_sub(ended.elapsed())
            })
    }

    fn drop_redo(&self) {
        if let Some((redo, _)) = self.next.lock().take() {
            redo.budget.stop();
        }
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
        self.drop_redo();
        // The revision is about to move, and not because the index did.
        self.told.fetch_add(1, Ordering::Relaxed);
        true
    }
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
