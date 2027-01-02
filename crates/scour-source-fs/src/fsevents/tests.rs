use super::*;
use scour_core::Source as _;

#[derive(Debug, Default)]
struct Collected(Mutex<Vec<Change>>);

#[derive(Debug)]
struct Into(Arc<Collected>);

impl ChangeSink for Into {
    fn emit(&self, change: Change) {
        self.0.0.lock().expect("changes").push(change);
    }
}

/// The paths, as `+file`, `-gone` and `?walked`, that arrived until `enough`.
fn until(heard: &Collected, enough: impl Fn(&[String]) -> bool) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let said: Vec<String> = heard
            .0
            .lock()
            .expect("changes")
            .iter()
            .map(|c| match c {
                Change::Upsert(e) => format!("+{}", e.path),
                Change::RemoveSubtree { path } => format!("-{path}"),
                Change::Rescan { path } => format!("?{path}"),
                #[allow(unreachable_patterns)]
                _ => String::new(),
            })
            .collect();
        if enough(&said) {
            return said;
        }
        assert!(Instant::now() < end, "never heard: {said:#?}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn watch(source: &FsSource) -> (Box<dyn WatchHandle>, Arc<Collected>) {
    let heard = Arc::new(Collected::default());
    let into = Box::new(Into(Arc::clone(&heard)));
    let handle = source.watch(&ScanOptions::default(), into).expect("watch");
    (handle, heard)
}

/// A watch without a thread of its own: the test takes each turn.
fn by_hand(source: &FsSource) -> (Watching, Reader, Receiver<Heeded>, Arc<Collected>) {
    let rules = Rules::from_options(&ScanOptions::default());
    let rules: SharedRules = Arc::new(std::sync::RwLock::new(Arc::new(rules)));
    let heard = Arc::new(Collected::default());
    let sink: Arc<dyn ChangeSink> = Arc::new(Into(Arc::clone(&heard)));
    let (watching, reader, events) = listen(source, &rules, &sink, None).expect("a stream");
    (watching, reader, events, heard)
}

/// A change without a path, as the stream says it.
fn of(id: FSEventStreamEventId, flags: FSEventStreamEventFlags) -> Heeded {
    let path = Vec::new();
    Heeded { path, flags, id }
}

fn has(said: &[String], what: String) -> bool {
    said.contains(&what)
}

/// What happened while nobody watched is heard by the next one, and only where a
/// whole walk ended before.
#[test]
fn what_changed_while_nobody_watched_is_heard() {
    let (tmp, state) = (
        tempfile::tempdir().expect("t"),
        tempfile::tempdir().expect("t"),
    );
    // As it is given, not as it resolves: `/var` is a link on a Mac.
    let root = tmp.path().to_owned();
    let source = || {
        FsSource::new(SourceId(3), "t", vec![root.clone()])
            .with_journal_dir(Some(state.path().to_owned()))
    };
    let at = |n: &str| root.join(n).to_string_lossy().into_owned();
    std::fs::write(at("goes"), b"x").expect("write");

    let (first, heard) = watch(&source());
    assert!(!first.caught_up(), "nothing was kept yet");
    std::fs::write(at("seen"), b"x").expect("write");
    until(&heard, |s| has(s, format!("+{}", at("seen"))));
    first.stop();
    let record = record_of(&[root.canonicalize().expect("real")]).expect("a record");
    // SAFETY: reads a counter.
    let now = unsafe { FSEventsGetCurrentEventId() };
    write_kept(&state.path().join("fsevents-3"), record, now as i64);

    // No walk ended: the position alone is not enough.
    let (second, _) = watch(&source());
    assert!(!second.caught_up());
    second.stop();

    source().walked(true);
    std::fs::write(at("meanwhile"), b"x").expect("write");
    std::fs::remove_file(at("goes")).expect("remove");
    std::fs::create_dir(at("folder")).expect("mkdir");
    let (third, heard) = watch(&source());
    assert!(third.caught_up());
    until(&heard, |s| {
        has(s, format!("+{}", at("meanwhile")))
            && has(s, format!("-{}", at("goes")))
            && has(s, format!("+{}", at("folder")))
    });
    third.stop();

    // Another record under the same path is another disk's.
    write_kept(&state.path().join("fsevents-3"), record ^ 1, now as i64);
    let (fourth, _) = watch(&source());
    assert!(!fourth.caught_up());
    fourth.stop();
    source().walked(true);
    source().walked(false);
    assert!(!state.path().join("walked-3").exists());
}

/// A rename that only changes the case leaves one name, and a folder removed and
/// made again keeps nothing of the first.
#[test]
fn a_name_that_changed_case_is_one_name() {
    let tmp = tempfile::tempdir().expect("t");
    let root = tmp.path().canonicalize().expect("real");
    let at = |n: &str| root.join(n).to_string_lossy().into_owned();
    std::fs::write(at("Rapor.txt"), b"x").expect("write");
    std::fs::create_dir(at("dir")).expect("mkdir");
    std::fs::write(at("dir/old"), b"x").expect("write");
    let (handle, heard) = watch(&FsSource::new(SourceId(0), "t", vec![root.clone()]));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::rename(at("Rapor.txt"), at("rapor.txt")).expect("rename");
    std::fs::remove_dir_all(at("dir")).expect("remove");
    std::fs::create_dir(at("dir")).expect("mkdir");
    let gone = |s: &String| s == &format!("-{}", at("dir")) || s == &format!("-{}", at("dir/old"));
    let said = until(&heard, |s| {
        has(s, format!("+{}", at("rapor.txt")))
            && has(s, format!("+{}", at("dir")))
            && s.iter().any(gone)
    });
    handle.stop();
    if std::fs::symlink_metadata(at("RAPOR.TXT")).is_ok() {
        assert!(!has(&said, format!("+{}", at("Rapor.txt"))), "{said:#?}");
        assert!(has(&said, format!("-{}", at("Rapor.txt"))), "{said:#?}");
    }
}

/// What is made in a new folder is told of by itself, and the folder not walked
/// for it. Of what a folder came with, moved here or cloned, nothing is said.
#[test]
fn only_a_folder_that_came_with_something_is_walked() {
    let (tmp, away) = (
        tempfile::tempdir().expect("t"),
        tempfile::tempdir().expect("t"),
    );
    let root = tmp.path().canonicalize().expect("real");
    let at = |n: &str| root.join(n).to_string_lossy().into_owned();
    let from = away.path().join("full");
    std::fs::create_dir(&from).expect("mkdir");
    std::fs::write(from.join("in"), b"x").expect("write");
    let (handle, heard) = watch(&FsSource::new(SourceId(6), "t", vec![root.clone()]));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::create_dir(at("made")).expect("mkdir");
    std::fs::write(at("made/in"), b"x").expect("write");
    let text = |p: &Path| CString::new(p.as_os_str().as_bytes()).expect("a path");
    let (one, other) = (text(&from), text(Path::new(&at("cloned"))));
    // SAFETY: two paths ending in a nul. A disk that cannot clone says so.
    let cloned = unsafe { libc::clonefile(one.as_ptr(), other.as_ptr(), 0) } == 0;
    std::fs::rename(&from, at("moved")).expect("move");
    let said = until(&heard, |s| {
        has(s, format!("+{}", at("made/in")))
            && has(s, format!("?{}", at("moved")))
            && (!cloned || has(s, format!("?{}", at("cloned"))))
    });
    handle.stop();
    assert!(has(&said, format!("+{}", at("made"))), "{said:#?}");
    assert!(!has(&said, format!("?{}", at("made"))), "{said:#?}");
}

/// Where nothing ever happens a position is kept all the same, or a quiet disk
/// would be walked at every start.
#[test]
fn a_quiet_place_is_read_on_too() {
    let (tmp, state) = (
        tempfile::tempdir().expect("t"),
        tempfile::tempdir().expect("t"),
    );
    let source = || {
        FsSource::new(SourceId(4), "t", vec![tmp.path().to_owned()])
            .with_journal_dir(Some(state.path().to_owned()))
    };
    let (first, _) = watch(&source());
    source().walked(true);
    let end = Instant::now() + Duration::from_secs(15);
    while !state.path().join("fsevents-4").exists() {
        assert!(Instant::now() < end, "never kept");
        std::thread::sleep(Duration::from_millis(50));
    }
    first.stop();
    let (second, _) = watch(&source());
    assert!(second.caught_up());
    second.stop();
}

/// The record joins what was said of a path in turn: a folder moved here, which
/// was lost, comes under the number of the change after it, which was told.
#[test]
fn what_the_record_adds_to_a_change_that_was_told_is_heard() {
    let tmp = tempfile::tempdir().expect("t");
    let root = tmp.path().canonicalize().expect("real");
    let (_watching, mut reader, _events, _) = by_hand(&FsSource::new(SourceId(7), "t", vec![root]));
    let later = reader.read_to + 7;
    assert!(reader.is_news(&of(later, CREATED)));
    assert!(reader.is_news(&of(later, CREATED)), "nothing is lost");
    assert!(!reader.is_news(&of(later, LOST_TRACK | NOT_PASSED_ON)));
    assert!(reader.is_news(&of(later + 1, CREATED)));
    assert!(!reader.is_news(&of(later + 1, CREATED)), "told already");
    assert!(reader.is_news(&of(later + 1, CREATED | RENAMED)));
    assert!(!reader.is_missed(&of(later + 1, CREATED)), "told already");
    assert!(reader.is_missed(&of(later + 2, CREATED)));
    assert!(!reader.is_missed(&of(later + 3, MOUNT)), "the disk itself");
}

/// Bursts too fast to be told of are read from the record: every file is heard
/// of, the root is not walked for it, and the watch goes on.
#[test]
fn a_burst_that_was_lost_is_read_from_the_record() {
    let tmp = tempfile::tempdir().expect("t");
    let root = tmp.path().canonicalize().expect("real");
    let at = |n: &str| root.join(n).to_string_lossy().into_owned();
    let source = FsSource::new(SourceId(5), "t", vec![root.clone()]);
    // Nothing is taken while files are made.
    let (watching, mut reader, events, heard) = by_hand(&source);
    let mut files = std::collections::HashSet::new();
    let mut readings = 0;
    // A machine busy with other work makes files too slowly to lose many.
    while readings < 3 && files.len() < 100_000 {
        for i in files.len()..files.len() + 2_000 {
            std::fs::write(at(&format!("f{i}")), b"").expect("write");
            files.insert(at(&format!("f{i}")));
        }
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            let before = reader.reading.is_some();
            assert!(reader.turn(&events));
            readings += u32::from(!before && reader.reading.is_some());
        }
    }
    assert!(readings > 0, "nothing was lost");
    files.insert(at("after"));
    std::fs::write(at("after"), b"").expect("write");
    let end = Instant::now() + Duration::from_secs(30);
    while !files.is_empty() {
        assert!(Instant::now() < end, "never heard of {}", files.len());
        assert!(reader.turn(&events));
        for change in heard.0.lock().expect("changes").drain(..) {
            match change {
                Change::Upsert(entry) => drop(files.remove(&entry.path)),
                Change::Rescan { path } => panic!("{path} is walked"),
                _ => {}
            }
        }
    }
    // Beside the reader: it waits for what it was handing over to be taken.
    let stopping = std::thread::spawn(|| Box::new(watching).stop());
    while reader.turn(&events) {}
    stopping.join().expect("stopped");
}

/// What was lost and not read when a watch ends is read by the next one, from
/// the position kept; where there is none the roots are walked.
#[test]
fn a_loss_is_not_forgotten_when_the_watch_ends() {
    let (tmp, state) = (
        tempfile::tempdir().expect("t"),
        tempfile::tempdir().expect("t"),
    );
    let root = tmp.path().to_owned();
    let source = FsSource::new(SourceId(8), "t", vec![root.clone()])
        .with_journal_dir(Some(state.path().to_owned()));
    let record = record_of(&[root.canonicalize().expect("real")]).expect("a record");
    let ended = |is_kept: bool, is_lost: bool| {
        let (watching, mut reader, events, heard) = by_hand(&source);
        if is_kept {
            let at = again::latest() as i64;
            write_kept(&state.path().join("fsevents-8"), record, at);
            source.walked(true);
        }
        if is_lost {
            let later = reader.read_to + 1;
            assert!(!reader.is_news(&of(later, NOT_PASSED_ON)));
        }
        drop(watching);
        reader.run(&events);
        until(&heard, |_| true)
    };
    let walked = vec![format!("?{}", root.to_string_lossy())];
    assert_eq!(ended(false, true), walked);
    assert_eq!(ended(false, false), Vec::<String>::new());
    assert_eq!(ended(true, true), Vec::<String>::new());
}

/// Whoever stops a watch has heard all of it: the next one takes over from there.
#[test]
fn a_watch_is_stopped_once_it_has_told_what_it_heard() {
    #[derive(Debug)]
    struct Slow(Into);
    impl ChangeSink for Slow {
        fn emit(&self, change: Change) {
            std::thread::sleep(Duration::from_millis(2));
            self.0.emit(change);
        }
    }
    let tmp = tempfile::tempdir().expect("t");
    let heard = Arc::new(Collected::default());
    let handle = FsSource::new(SourceId(9), "t", vec![tmp.path().to_owned()])
        .watch(
            &ScanOptions::default(),
            Box::new(Slow(Into(Arc::clone(&heard)))),
        )
        .expect("watch");
    for i in 0..2 * QUEUED {
        std::fs::write(tmp.path().join(format!("f{i}")), b"").expect("write");
    }
    until(&heard, |said| !said.is_empty());
    handle.stop();
    let told = until(&heard, |_| true).len();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(until(&heard, |_| true).len(), told);
}
