//! Disks that misbehave, and engines that take over from one another.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use scour_core::{
    Caps, Change, ChangeSink, Entry, EntryId, EntrySink, Error, Result, ScanOptions, ScanReport,
    Source, SourceId, SourceInfo, SourceKind, WatchHandle,
};
use scour_engine::{Engine, EngineOptions};
use scour_index_native::NativeIndex;

fn entry(id: u32, path: &str) -> Entry {
    Entry {
        id: EntryId::path_hash(SourceId(id), path),
        path: path.to_owned(),
        is_dir: false,
        meta: scour_core::Meta::UNKNOWN,
    }
}

/// A disk of `files` files that can hang in the middle of a walk, or in being
/// watched, until it is let go.
#[derive(Debug, Default)]
struct Disk {
    id: u32,
    files: usize,
    hangs: AtomicBool,
    watch_hangs: AtomicBool,
    /// The walk waits after half of its rows for this long.
    slow_ms: AtomicU64,
    walks: AtomicU64,
    /// What the engine said of its walks: 1 ended and on disk, 2 one is owed.
    said: AtomicU64,
    sink: Arc<Mutex<Option<Box<dyn ChangeSink>>>>,
}

impl Disk {
    fn new(id: u32, files: usize) -> Arc<Disk> {
        Arc::new(Disk {
            id,
            files,
            ..Disk::default()
        })
    }

    fn root(&self) -> String {
        format!("/d{}", self.id)
    }

    fn emit(&self, change: Change) {
        let sink = self.sink.lock();
        sink.as_ref().expect("watched").emit(change);
    }
}

fn wait_while(hung: &AtomicBool) {
    while hung.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Source for Disk {
    fn id(&self) -> SourceId {
        SourceId(self.id)
    }
    fn describe(&self) -> SourceInfo {
        SourceInfo {
            id: self.id(),
            name: format!("d{}", self.id),
            kind: SourceKind::Local,
            roots: vec![self.root()],
            caps: Caps::WATCH,
        }
    }
    fn caps(&self) -> Caps {
        Caps::WATCH
    }
    fn disk(&self) -> Option<String> {
        Some(self.root())
    }
    fn walked(&self, whole: bool) {
        self.said
            .store(if whole { 1 } else { 2 }, Ordering::Relaxed);
    }
    fn scan(&self, _: &ScanOptions, sink: &mut dyn EntrySink) -> Result<ScanReport> {
        self.walks.fetch_add(1, Ordering::Relaxed);
        let stopped = ScanReport {
            cancelled: true,
            ..Default::default()
        };
        for n in 0..self.files {
            if n == self.files / 2 {
                wait_while(&self.hangs);
                std::thread::sleep(Duration::from_millis(self.slow_ms.load(Ordering::Relaxed)));
            }
            let path = format!("{}/{n:04}.txt", self.root());
            if sink.push(entry(self.id, &path)).is_stop() {
                return Ok(stopped);
            }
        }
        Ok(ScanReport {
            entries: self.files as u64,
            vouched: vec![self.root()],
            ..Default::default()
        })
    }
    fn watch(&self, _: &ScanOptions, sink: Box<dyn ChangeSink>) -> Result<Box<dyn WatchHandle>> {
        wait_while(&self.watch_hangs);
        *self.sink.lock() = Some(sink);
        Ok(Box::new(Watching(Arc::clone(&self.sink))))
    }
    fn open(&self, _: &EntryId) -> Result<Box<dyn Read + Send>> {
        Err(Error::unsupported("content"))
    }
    fn stat(&self, path: &str) -> Result<Entry> {
        Err(Error::NotFound { path: path.into() })
    }
}

#[derive(Debug)]
struct Watching(Arc<Mutex<Option<Box<dyn ChangeSink>>>>);

impl WatchHandle for Watching {
    fn stop(self: Box<Self>) {
        *self.0.lock() = None;
    }
}

fn index() -> (tempfile::TempDir, Arc<NativeIndex>) {
    let dir = tempfile::tempdir().expect("temp");
    let index = Arc::new(NativeIndex::open_or_create(dir.path()).expect("index"));
    (dir, index)
}

fn options() -> EngineOptions {
    EngineOptions {
        commit_interval: Duration::from_millis(50),
        commit_idle: Duration::from_millis(50),
        walk_stall: Duration::from_millis(400),
        ..EngineOptions::default()
    }
}

fn engine(disks: &[&Arc<Disk>], index: &Arc<NativeIndex>, opts: EngineOptions) -> Engine {
    let sources = disks.iter().map(|d| Arc::clone(d) as Arc<dyn Source>);
    Engine::new(sources.collect(), Arc::clone(index) as _, opts)
}

fn count(engine: &Engine, query: &str) -> u64 {
    let page = scour_core::Page::new(0, 1);
    let found = engine.search(query, scour_core::SortKey::Name, false, page);
    found.expect("search").total
}

fn until(what: &str, most: Duration, test: impl Fn() -> bool) -> Duration {
    let began = Instant::now();
    while !test() {
        assert!(
            began.elapsed() < most,
            "still not so after {most:?}: {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    began.elapsed()
}

/// One disk hangs in the middle of a walk: the other's rows are in, its changes go
/// on being indexed, nothing of the hung one is taken for deleted, and the engine
/// still stops. Once it answers again it is walked again.
#[test]
fn a_hung_disk_costs_its_own_rows_only() {
    let (_dir, index) = index();
    let (good, bad) = (Disk::new(1, 100), Disk::new(2, 100));
    let e = engine(&[&good, &bad], &index, options());
    e.cover_then_walk(true).expect("start");
    until("both disks walked", Duration::from_secs(10), || {
        !e.walking() && count(&e, "under:/d1") == 100 && count(&e, "under:/d2") == 100
    });
    bad.hangs.store(true, Ordering::Relaxed);
    e.rescan(None).expect("rescan");
    until("the pass ends without it", Duration::from_secs(10), || {
        good.walks.load(Ordering::Relaxed) == 2 && !e.walking()
    });
    assert_eq!(count(&e, "under:/d2"), 100, "not seen is not gone");
    assert!(e.walks()["d2"].problem.contains("stopped answering"));
    good.emit(Change::Upsert(entry(1, "/d1/yeni.txt")));
    until("a change on the good disk", Duration::from_secs(5), || {
        count(&e, "yeni") == 1
    });
    // Asked for again while its last walk is still in the call that hangs.
    e.rescan(None).expect("rescan");
    until("the good disk alone", Duration::from_secs(10), || {
        good.walks.load(Ordering::Relaxed) == 3 && !e.walking()
    });
    assert_eq!(
        bad.walks.load(Ordering::Relaxed),
        2,
        "no second thread in it"
    );
    let began = Instant::now();
    e.shutdown();
    assert!(began.elapsed() < Duration::from_secs(5));
    bad.hangs.store(false, Ordering::Relaxed);
}

/// A walk that cannot finish does not keep the engine from stopping.
#[test]
fn an_engine_stops_in_the_middle_of_a_walk_that_hangs() {
    let (_dir, index) = index();
    let bad = Disk::new(1, 100);
    bad.hangs.store(true, Ordering::Relaxed);
    let opts = EngineOptions {
        walk_stall: Duration::from_secs(600),
        ..options()
    };
    let e = engine(&[&bad], &index, opts);
    e.rescan(None).expect("rescan");
    until("the walk began", Duration::from_secs(5), || {
        bad.walks.load(Ordering::Relaxed) == 1
    });
    let began = Instant::now();
    e.shutdown();
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    bad.hangs.store(false, Ordering::Relaxed);
}

/// A disk that hangs in being watched holds up neither the others' watches nor
/// what asks how they are kept.
#[test]
fn a_disk_slow_to_be_watched_holds_up_no_other() {
    let (_dir, index) = index();
    let (good, bad) = (Disk::new(1, 10), Disk::new(2, 10));
    bad.watch_hangs.store(true, Ordering::Relaxed);
    let e = Arc::new(engine(&[&bad, &good], &index, options()));
    let starting = {
        let e = Arc::clone(&e);
        std::thread::spawn(move || e.start_watching())
    };
    until("the good disk is watched", Duration::from_secs(5), || {
        e.keeping()["d1"].live && !e.keeping()["d2"].live
    });
    bad.watch_hangs.store(false, Ordering::Relaxed);
    assert_eq!(starting.join().expect("thread").expect("watch"), 2);
}

/// A file made while a long walk goes on is found during it, and one deleted
/// during it is gone after it although the walk still pushed its row.
#[test]
fn changes_are_taken_in_during_a_walk() {
    let (_dir, index) = index();
    let disk = Disk::new(1, 100);
    let opts = EngineOptions {
        walk_stall: Duration::from_secs(60),
        ..options()
    };
    let e = Arc::new(engine(&[&disk], &index, opts));
    e.cover_then_walk(true).expect("start");
    until("walked once", Duration::from_secs(10), || {
        !e.walking() && count(&e, "under:/d1") == 100
    });
    // Somebody is looking: a window waits for changes.
    let looking = Arc::new(AtomicBool::new(true));
    let window = {
        let (e, looking) = (Arc::clone(&e), Arc::clone(&looking));
        std::thread::spawn(move || {
            while looking.load(Ordering::Relaxed) {
                let seen = e.status().revision;
                e.await_change(seen, Duration::from_millis(200));
            }
        })
    };
    disk.slow_ms.store(4_000, Ordering::Relaxed);
    e.rescan(None).expect("rescan");
    until(
        "the second walk is under way",
        Duration::from_secs(5),
        || disk.walks.load(Ordering::Relaxed) == 2,
    );
    // One row the walk has passed, one it has yet to push.
    let gone = |path: &str| Change::RemoveSubtree { path: path.into() };
    disk.emit(gone("/d1/0001.txt"));
    disk.emit(gone("/d1/0099.txt"));
    std::thread::sleep(Duration::from_millis(1_100));
    disk.emit(Change::Upsert(entry(1, "/d1/yeni.txt")));
    until("found before the walk ends", Duration::from_secs(2), || {
        count(&e, "yeni") == 1
    });
    assert!(e.walking(), "the walk was still going on");
    until("the walk ends", Duration::from_secs(10), || !e.walking());
    until("what went stays gone", Duration::from_secs(5), || {
        count(&e, "under:/d1") == 99 && count(&e, "yeni") == 1
    });
    looking.store(false, Ordering::Relaxed);
    window.join().expect("window");
}

/// Between one engine and the next nothing is lost: not what was queued, not what
/// happened while neither was there, not a walk cut short — and a disk that is no
/// longer indexed brings nothing back.
#[test]
fn an_engine_takes_over_what_the_last_one_left() {
    let (_dir, index) = index();
    let (stays, goes) = (Disk::new(1, 100), Disk::new(2, 100));
    let opts = EngineOptions {
        walk_stall: Duration::from_secs(60),
        ..options()
    };
    let old = engine(&[&stays, &goes], &index, opts.clone());
    old.cover_then_walk(true).expect("start");
    until("walked", Duration::from_secs(10), || {
        !old.walking() && count(&old, "under:/d1") == 100
    });
    let made = |id: u32, name: &str| Change::Upsert(entry(id, &format!("/d{id}/{name}")));
    let from_old = |c: Change| stays.emit(c);
    from_old(made(1, "once.txt"));
    assert!(old.retire().is_empty(), "no walk was cut short");
    // Neither engine works now, and the old one's watches go on hearing.
    from_old(made(1, "arada.txt"));
    goes.emit(made(2, "gidenden.txt"));
    scour_core::Index::forget(&*index, SourceId(2)).expect("forget");
    let new = engine(&[&stays], &index, opts.clone());
    new.succeed(&old);
    until("both changes", Duration::from_secs(5), || {
        count(&new, "once") == 1 && count(&new, "arada") == 1
    });
    assert_eq!(count(&new, "gidenden"), 0, "a disk that went stays gone");
    drop(old);
    assert_eq!(
        stays.walks.load(Ordering::Relaxed),
        1,
        "nothing walked again"
    );

    stays.slow_ms.store(300, Ordering::Relaxed);
    new.rescan(None).expect("rescan");
    until("a walk is under way", Duration::from_secs(5), || {
        stays.walks.load(Ordering::Relaxed) == 2
    });
    let unfinished = new.retire();
    assert!(unfinished.contains("d1"), "{unfinished:?}");
    let last = engine(&[&stays], &index, opts);
    last.walk_sources(&unfinished).expect("walk");
    until("walked after all", Duration::from_secs(10), || {
        stays.walks.load(Ordering::Relaxed) == 3 && !last.walking()
    });
}

/// A disk whose watch can read on from the last run is told when a whole walk is
/// on disk, and when one is owed: started without one, it must be walked.
#[test]
fn a_disk_hears_whether_its_walk_ended() {
    let (_dir, index) = index();
    let disk = Disk::new(1, 100);
    let e = engine(&[&disk], &index, options());
    e.cover_then_walk(true).expect("start");
    until("walked", Duration::from_secs(10), || {
        !e.walking() && count(&e, "under:/d1") == 100
    });
    e.shutdown();
    assert_eq!(disk.said.load(Ordering::Relaxed), 1);

    disk.slow_ms.store(1_000, Ordering::Relaxed);
    let e = engine(&[&disk], &index, options());
    e.rescan(None).expect("rescan");
    until("the walk began", Duration::from_secs(5), || {
        disk.walks.load(Ordering::Relaxed) == 2
    });
    e.shutdown();
    assert_eq!(disk.said.load(Ordering::Relaxed), 2, "cut short");
    drop(e);

    // One asked for and never begun, behind another disk's.
    let other = Disk::new(2, 100);
    other.slow_ms.store(1_000, Ordering::Relaxed);
    let e = engine(&[&other, &disk], &index, options());
    e.rescan(Some("/d2".into())).expect("rescan");
    until("the walk began", Duration::from_secs(5), || {
        other.walks.load(Ordering::Relaxed) == 1
    });
    disk.said.store(0, Ordering::Relaxed);
    e.rescan(Some("/d1".into())).expect("rescan");
    e.shutdown();
    assert_eq!(disk.said.load(Ordering::Relaxed), 2, "never begun");
}

static DIED: AtomicBool = AtomicBool::new(false);

/// The engine's own thread dying is said, not hidden behind searches that work.
#[test]
fn a_worker_that_dies_is_reported() {
    #[derive(Debug)]
    struct Broken;
    impl Source for Broken {
        fn id(&self) -> SourceId {
            SourceId(1)
        }
        fn describe(&self) -> SourceInfo {
            SourceInfo {
                id: SourceId(1),
                name: "broken".into(),
                kind: SourceKind::Local,
                roots: vec!["/x".into()],
                caps: Caps::empty(),
            }
        }
        fn caps(&self) -> Caps {
            Caps::empty()
        }
        fn patience(&self) -> Duration {
            panic!("a bug, for the test")
        }
        fn scan(&self, _: &ScanOptions, _: &mut dyn EntrySink) -> Result<ScanReport> {
            Ok(ScanReport::default())
        }
        fn watch(&self, _: &ScanOptions, _: Box<dyn ChangeSink>) -> Result<Box<dyn WatchHandle>> {
            Err(Error::unsupported("watch"))
        }
        fn open(&self, _: &EntryId) -> Result<Box<dyn Read + Send>> {
            Err(Error::unsupported("content"))
        }
        fn stat(&self, path: &str) -> Result<Entry> {
            Err(Error::NotFound { path: path.into() })
        }
    }
    let (_dir, index) = index();
    let opts = EngineOptions {
        on_death: Some(|| DIED.store(true, Ordering::Relaxed)),
        ..options()
    };
    let e = Engine::new(vec![Arc::new(Broken)], index as _, opts);
    until("told", Duration::from_secs(5), || {
        DIED.load(Ordering::Relaxed)
    });
    drop(e);
}
