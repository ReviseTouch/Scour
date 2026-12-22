//! Walks on threads of their own, one lane a disk, so a disk that stops
//! answering in the middle of one costs its own rows and nobody else's.

use super::*;
use scour_core::{ScanOptions, ScanReport};
use std::collections::VecDeque;

/// What one walk brought back.
pub(super) struct LaneWalk {
    pub(super) source: usize,
    pub(super) report: Result<ScanReport>,
    pub(super) seen: u64,
    pub(super) failed: bool,
    pub(super) took: Duration,
}

/// A walk's sign of life, and how it is told that nobody waits for it any more.
#[derive(Debug, Default)]
pub(super) struct Beat {
    pub(super) count: AtomicU64,
    pub(super) left: AtomicBool,
}

impl Beat {
    pub(super) fn on(&self) {
        self.count.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn is_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
    }
}

/// A disk being walked: its thread, the sources it has yet to bring back, and
/// when it last showed that it is getting anywhere.
struct Lane {
    beat: Arc<Beat>,
    thread: Option<JoinHandle<()>>,
    left: VecDeque<usize>,
    count: u64,
    moved: Instant,
}

/// How long a stopping engine waits for a walk to reach its next row.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// How often a walk is looked at while nothing arrives.
const LOOK: Duration = Duration::from_millis(100);

/// Walk every lane's sources and wait for them, taking changes in meanwhile. A
/// lane that shows no progress for [`EngineOptions::walk_stall`] is left behind:
/// its thread sits in a call that may never return, and nothing can end that.
pub(super) fn walk(
    shared: &Arc<Shared>,
    lanes: Vec<Vec<usize>>,
    opts: &ScanOptions,
    intake: &mut Intake,
) -> Vec<LaneWalk> {
    let (done, brought) = unbounded::<LaneWalk>();
    let counter = Arc::new(AtomicU64::new(0));
    let mut running: Vec<Lane> = lanes
        .into_iter()
        .map(|sources| start(shared, sources, opts, &counter, &done))
        .collect();
    drop(done);
    let mut out = Vec::new();
    let mut stopping: Option<Instant> = None;
    while running.iter().any(|l| !l.left.is_empty()) {
        let more = if intake.is_full() {
            crossbeam_channel::never()
        } else {
            intake.changes.clone()
        };
        crossbeam_channel::select! {
            recv(brought) -> walk => match walk {
                Ok(w) => {
                    settle(&mut running, w.source);
                    out.push(w);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            },
            recv(more) -> change => match change {
                Ok(c) => intake.during_a_walk(shared, *c),
                Err(_) => std::thread::sleep(LOOK),
            },
            default(LOOK) => {}
        }
        if stopping.is_none() && shared.stop.load(Ordering::Relaxed) {
            stopping = Some(Instant::now());
        }
        for lane in running.iter_mut().filter(|l| !l.left.is_empty()) {
            let count = lane.beat.count.load(Ordering::Relaxed);
            if count != lane.count {
                (lane.count, lane.moved) = (count, Instant::now());
            }
            let ended = lane.thread.as_ref().is_none_or(JoinHandle::is_finished);
            if ended && brought.is_empty() {
                // It panicked: what it did not bring back is walked again.
                out.extend(lane.left.drain(..).map(|i| lost(i, "the walk failed")));
            } else if stopping.is_some_and(|at| at.elapsed() >= STOP_WAIT)
                || lane.moved.elapsed() >= shared.opts.walk_stall
            {
                out.extend(leave(shared, lane));
            }
        }
    }
    for i in out.iter().map(|w| w.source) {
        shared.walking[i].store(false, Ordering::Relaxed);
    }
    out
}

fn settle(running: &mut [Lane], source: usize) {
    for lane in running {
        lane.left.retain(|&i| i != source);
    }
}

fn lost(source: usize, why: &str) -> LaneWalk {
    LaneWalk {
        source,
        report: Err(Error::Io { detail: why.into() }),
        seen: 0,
        failed: true,
        took: Duration::ZERO,
    }
}

/// Stop waiting for a lane. Nothing it finds from here on reaches the index, and
/// its sources are not walked again until its thread is back.
fn leave(shared: &Shared, lane: &mut Lane) -> Vec<LaneWalk> {
    lane.beat.left.store(true, Ordering::Release);
    let thread = lane.thread.take().map(Arc::new);
    lane.left
        .drain(..)
        .map(|i| {
            *shared.stuck[i].lock() = thread.clone();
            if !shared.stop.load(Ordering::Relaxed) {
                scour_core::note!(
                    "scourd: {} stopped answering in the middle of a walk; the other disks go on \
                     without it",
                    shared.sources[i].describe().name
                );
            }
            lost(i, "the disk stopped answering")
        })
        .collect()
}

/// Is a walk of this source, given up on, still in the call it never came back from?
pub(super) fn is_stuck(shared: &Shared, source: usize) -> bool {
    let mut held = shared.stuck[source].lock();
    if held.as_ref().is_some_and(|t| t.is_finished()) {
        *held = None;
    }
    held.is_some()
}

fn start(
    shared: &Arc<Shared>,
    sources: Vec<usize>,
    opts: &ScanOptions,
    counter: &Arc<AtomicU64>,
    done: &Sender<LaneWalk>,
) -> Lane {
    let beat = Arc::new(Beat::default());
    let left: VecDeque<usize> = sources.iter().copied().collect();
    let thread = {
        let (shared, opts, done) = (Arc::clone(shared), opts.clone(), done.clone());
        let (beat, counter) = (Arc::clone(&beat), Arc::clone(counter));
        std::thread::Builder::new()
            .name("scour-walk".into())
            .spawn(move || {
                for i in sources {
                    if beat.is_left() || done.send(one(&shared, i, &opts, &beat, &counter)).is_err()
                    {
                        return;
                    }
                }
            })
            .ok()
    };
    Lane {
        beat,
        thread,
        left,
        count: 0,
        moved: Instant::now(),
    }
}

/// One source, from beginning to end, on the thread of its lane.
fn one(
    shared: &Arc<Shared>,
    source: usize,
    opts: &ScanOptions,
    beat: &Arc<Beat>,
    counter: &Arc<AtomicU64>,
) -> LaneWalk {
    let src = Arc::clone(&shared.sources[source]);
    let started = Instant::now();
    // A disk the index holds nothing of shows its rows as they are found: nothing
    // else can answer for it until this walk does. Any other walk only corrects
    // what is already there. Per disk, not per index: the second disk of a first
    // run was minutes of nothing (eight on a Windows machine, 17 November).
    let whole = opts.subtree.is_none();
    if whole {
        shared.walking[source].store(true, Ordering::Relaxed);
    }
    let first = whole && holds_nothing(&*shared.index, &src.describe().roots);
    let mut sink = ToIndex {
        index: Arc::clone(&shared.index),
        seen: 0,
        buffer: Vec::with_capacity(BATCH),
        stop: Arc::clone(shared),
        failed: false,
        show: first.then(|| Show {
            at: Instant::now() + SHOW_FIRST,
            every: SHOW_FIRST,
        }),
        counter: Arc::clone(counter),
        beat: Arc::clone(beat),
    };
    let report = src.scan(opts, &mut sink);
    sink.flush();
    if whole {
        shared.walking[source].store(false, Ordering::Relaxed);
    }
    LaneWalk {
        source,
        report,
        seen: sink.seen,
        failed: sink.failed,
        took: started.elapsed(),
    }
}
