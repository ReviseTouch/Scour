//! Stopping an engine: for good, or for another to take over from.

use super::*;

/// What an engine that is being replaced had not come to.
#[derive(Debug, Default)]
pub(super) struct Unfinished {
    pub(super) walks: Vec<usize>,
    pub(super) changes: Vec<Change>,
}

/// How long the worker may take to write down what it has. A disk that stopped
/// answering can hold it for ever, and what is on disk is whole at any moment.
const WORKER_WAIT: Duration = Duration::from_secs(30);

/// The same for the watchers' threads, which have nothing to write.
const WATCH_STOP: Duration = Duration::from_secs(5);

/// Wait for a thread to end, but not for ever. Says whether it did.
fn join_within(thread: JoinHandle<()>, most: Duration) -> bool {
    let until = Instant::now() + most;
    while !thread.is_finished() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = thread.join();
    true
}

impl Engine {
    /// Stop watching, finish what is queued, and commit. Once: the second call
    /// — `Drop`, from whichever request held the engine last — may come after
    /// another engine has taken the index over.
    pub fn shutdown(&self) {
        if self.stopped_already() {
            self.stop_watching();
            return;
        }
        // Before the worker, which takes in what they still have to say.
        self.stop_watching();
        self.stop_worker();
    }

    /// Stop for another engine to take the index over, and say by name whose whole
    /// walk was asked for and did not finish. The watches go on: what they hear is
    /// kept for [`Engine::succeed`].
    pub fn retire(&self) -> std::collections::HashSet<String> {
        self.shared.retiring.store(true, Ordering::Release);
        if self.stopped_already() {
            return Default::default();
        }
        self.stop_worker();
        let walks = std::mem::take(&mut self.shared.unfinished.lock().walks);
        walks
            .into_iter()
            .chain((0..self.shared.sources.len()).filter(|&i| is_stuck(&self.shared, i)))
            .map(|i| self.shared.sources[i].describe().name)
            .collect()
    }

    /// Take over from an engine that retired, once this one watches: whatever its
    /// watches heard in between is this one's to index.
    pub fn succeed(&self, old: &Engine) {
        let held = std::mem::take(&mut old.shared.unfinished.lock().changes);
        held.into_iter().for_each(|c| self.inherit(c));
        // Emptied while they stop: a watcher waiting on a full queue cannot.
        std::thread::scope(|scope| {
            let stopping = scope.spawn(|| old.stop_watching());
            while !stopping.is_finished() {
                if let Ok(c) = old.arrivals.recv_timeout(Duration::from_millis(20)) {
                    self.inherit(*c);
                }
            }
        });
        old.arrivals.try_iter().for_each(|c| self.inherit(*c));
    }

    /// A change the engine before this one heard of, if it is about a source this
    /// one has: a disk that went takes its rows with it, and they stay gone.
    fn inherit(&self, change: Change) {
        let owner = self.owner_of(change.path());
        let ours = match &change {
            Change::Upsert(e) => {
                owner.is_some_and(|i| self.shared.sources[i].id() == e.id.source)
            }
            Change::Rescan { path } if path.is_empty() => true,
            _ => owner.is_some(),
        };
        if ours {
            let _ = self.changes.send(Box::new(change));
        }
    }

    /// Mark the engine stopped and wake whoever waits on it; true when it was.
    fn stopped_already(&self) -> bool {
        let was = {
            let _held = self.shared.waiters.0.lock();
            self.shared.stop.swap(true, Ordering::AcqRel)
        };
        self.shared.waiters.1.notify_all();
        was
    }

    fn stop_watching(&self) {
        // Never hold the watch lock across a join: the consumer takes it too.
        let handles = std::mem::take(&mut *self.shared.watches.lock());
        if handles.is_empty() {
            return;
        }
        let stopping = std::thread::spawn(move || {
            for (_, h) in handles {
                h.stop();
            }
        });
        join_within(stopping, WATCH_STOP);
    }

    fn stop_worker(&self) {
        let _ = self.jobs.send(Job::Stop);
        let _ = self.prepare_stop.try_send(());
        let worker = self.worker.lock().take();
        let preparer = self.preparer.lock().take();
        let ended = worker.is_none_or(|h| join_within(h, WORKER_WAIT));
        if !ended {
            scour_core::note!(
                "scourd: a disk does not answer; stopping without what was still waiting on it"
            );
        }
        if let Some(h) = preparer {
            join_within(h, WORKER_WAIT);
        }
        let merging = self.shared.merging.lock().take();
        if let Some(h) = merging {
            join_within(h, WORKER_WAIT);
        }
        self.shared.zips.flush();
        let _ = self.shared.index.commit();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
