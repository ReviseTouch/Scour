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
            && has(s, format!("?{}", at("folder")))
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
    let said = until(&heard, |s| {
        has(s, format!("+{}", at("rapor.txt"))) && has(s, format!("?{}", at("dir")))
    });
    handle.stop();
    if std::fs::symlink_metadata(at("RAPOR.TXT")).is_ok() {
        assert!(!has(&said, format!("+{}", at("Rapor.txt"))), "{said:#?}");
        assert!(has(&said, format!("-{}", at("Rapor.txt"))), "{said:#?}");
    }
    let gone = |s: &String| s == &format!("-{}", at("dir")) || s == &format!("-{}", at("dir/old"));
    assert!(said.iter().any(gone), "{said:#?}");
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
