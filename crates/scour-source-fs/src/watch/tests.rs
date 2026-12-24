use super::*;
use std::sync::Mutex as PlMutex;

/// Everything a translation emitted, in order.
#[derive(Debug, Default)]
struct Collect(PlMutex<Vec<Change>>);

impl ChangeSink for Collect {
    fn emit(&self, change: Change) {
        self.0.lock().expect("the collector").push(change);
    }
}

#[cfg(not(target_os = "linux"))]
fn translated(event: Event) -> Vec<Change> {
    let collector = Arc::new(Collect::default());
    let sink: Arc<dyn ChangeSink> = Arc::clone(&collector) as Arc<dyn ChangeSink>;
    translate(
        scour_core::SourceId(0),
        true,
        &Rules::from_options(&ScanOptions::default()),
        &event,
        &sink,
    );
    collector.0.lock().expect("the collector").clone()
}

#[cfg(not(target_os = "linux"))]
#[test]
fn losing_track_asks_for_a_walk_even_when_it_cannot_say_where() {
    // A queue overflow arrives as `EventKind::Other` with the rescan flag and *no paths*.
    let overflow = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
    assert_eq!(
        translated(overflow),
        vec![Change::Rescan {
            path: String::new()
        }],
        "an empty path is how the engine is told to walk everything"
    );

    let somewhere = Event::new(EventKind::Other)
        .set_flag(notify::event::Flag::Rescan)
        .add_path("/home/u/Projeler".into());
    assert_eq!(
        translated(somewhere),
        vec![Change::Rescan {
            path: "/home/u/Projeler".into()
        }]
    );
}

/// FSEvents names the folder it lost track of: under an excluded one nothing is
/// walked, and certainly not everything.
#[cfg(not(target_os = "linux"))]
#[test]
fn losing_track_of_an_excluded_folder_walks_nothing() {
    let lost = |path: &str, opts: &ScanOptions| {
        let collector = Arc::new(Collect::default());
        let sink: Arc<dyn ChangeSink> = Arc::clone(&collector) as Arc<dyn ChangeSink>;
        let event = Event::new(EventKind::Other)
            .set_flag(notify::event::Flag::Rescan)
            .add_path(path.into());
        let rules = Rules::from_options(opts);
        translate(scour_core::SourceId(0), true, &rules, &event, &sink);
        collector.0.lock().expect("the collector").clone()
    };
    let mut opts = ScanOptions {
        exclude_paths: vec!["/home/u/out".into()],
        ..ScanOptions::default()
    };
    assert_eq!(lost("/home/u/out/deep", &opts), vec![]);
    // Something under it is wanted, so it is still walked.
    opts.allow = vec!["/home/u/out/keep".into()];
    assert_eq!(
        lost("/home/u/out", &opts),
        vec![Change::Rescan {
            path: "/home/u/out".into()
        }]
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn a_folder_under_a_recursive_watch_is_not_watched_again() {
    let held = vec![std::path::PathBuf::from("/home/u")];
    let is = |p: &str| is_held(&held, std::path::Path::new(p));
    assert!(is("/home/u/new/deep"));
    assert!(!is("/home/uther"));
    assert!(!is("/srv"));
    assert_eq!(is("/home/u"), cfg!(target_os = "macos"));
}

/// Directories appearing by the dozen, as in a build, while files are written
/// beside them: every file is heard of.
#[cfg(target_os = "macos")]
#[test]
fn covering_new_folders_loses_nothing_written_meanwhile() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let root = tmp.path().canonicalize().expect("canonical");
    let source = FsSource::new(scour_core::SourceId(0), "t", vec![root.clone()]);
    let collector = Arc::new(Collect::default());
    #[derive(Debug)]
    struct Into(Arc<Collect>);
    impl ChangeSink for Into {
        fn emit(&self, change: Change) {
            self.0.emit(change);
        }
    }
    let opts = ScanOptions::default();
    let handle = start(source, &opts, Box::new(Into(Arc::clone(&collector)))).expect("watch");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let mut wanted = std::collections::HashSet::new();
    for i in 0..60 {
        let dir = root.join(format!("d{i}"));
        std::fs::create_dir(&dir).expect("mkdir");
        for j in 0..5 {
            let file = root.join(format!("f{i}-{j}"));
            std::fs::write(&file, b"x").expect("write");
            wanted.insert(path::from_path(&file));
        }
        handle.cover(&path::from_path(&dir));
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !wanted.is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
        for change in collector.0.lock().expect("the changes").iter() {
            if let Change::Upsert(e) = change {
                wanted.remove(&e.path);
            }
        }
    }
    handle.stop();
    assert!(wanted.is_empty(), "{} files never heard of", wanted.len());
}

#[cfg(not(target_os = "linux"))]
#[test]
fn the_uncovered_list_stops_growing_instead_of_growing_forever() {
    // The paths are distinct, so nothing but the truncation bounds the list.
    let held: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    for round in 0..40 {
        let batch: Vec<String> = (0..200)
            .map(|i| format!("/home/u/proje/paket-{round:03}/altdizin-{i:03}"))
            .collect();
        let mut guard = held.lock().expect("the list");
        guard.extend(batch);
        guard.sort_unstable();
        guard.dedup();
        guard.truncate(MAX_SKIPPED);
    }
    let n = held.lock().expect("the list").len();
    assert_eq!(
        n, MAX_SKIPPED,
        "8,000 distinct uncovered subtrees were kept as {n}, not {MAX_SKIPPED}"
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn a_refused_subtree_is_still_named_when_there_are_few_of_them() {
    // 191 refused directories is the real report this list exists for.
    let mut skipped = Vec::new();
    for i in 0..191 {
        remember(&mut skipped, format!("/home/u/.local/share/waydroid/{i}"));
    }
    assert_eq!(skipped.len(), 191, "an ordinary report was truncated");

    for i in 0..MAX_SKIPPED * 2 {
        remember(&mut skipped, format!("/home/u/başka/{i}"));
    }
    assert_eq!(skipped.len(), MAX_SKIPPED);
}

#[cfg(unix)]
#[test]
fn a_path_that_cannot_be_read_is_not_a_path_that_is_gone() {
    // A directory with no execute bit deterministically gives `EACCES`.
    let tmp = tempfile::tempdir().expect("tmpdir");
    let dir = tmp.path().join("kapali");
    std::fs::create_dir(&dir).expect("mkdir");
    std::fs::write(dir.join("dosya.txt"), b"x").expect("write");
    let mut mode = std::fs::metadata(&dir).expect("stat").permissions();
    let was = std::os::unix::fs::PermissionsExt::mode(&mode);
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o600);
    std::fs::set_permissions(&dir, mode.clone()).expect("chmod");

    let inside = crate::path::from_path(&dir.join("dosya.txt"));
    let sink = Collect(PlMutex::new(Vec::new()));
    look(scour_core::SourceId(1), false, &inside, false, &sink);

    // Put the bit back before asserting, so a failure leaves nothing behind.
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, was);
    std::fs::set_permissions(&dir, mode).expect("chmod back");

    assert_eq!(
        sink.0.into_inner().unwrap(),
        vec![Change::Rescan {
            path: inside.clone()
        }],
        "an unreadable path was reported as deleted"
    );

    let missing = crate::path::from_path(&tmp.path().join("yok.txt"));
    let sink = Collect(PlMutex::new(Vec::new()));
    look(scour_core::SourceId(1), false, &missing, false, &sink);
    assert_eq!(
        sink.0.into_inner().unwrap(),
        vec![Change::RemoveSubtree { path: missing }]
    );
}

/// A sink that takes nothing until it is let go, as an engine busy elsewhere.
#[derive(Debug, Default)]
struct Held {
    open: PlMutex<bool>,
    turned: std::sync::Condvar,
    got: PlMutex<Vec<Change>>,
}

impl ChangeSink for Held {
    fn emit(&self, change: Change) {
        let mut open = self.open.lock().expect("the gate");
        while !*open {
            open = self.turned.wait(open).expect("the gate");
        }
        self.got.lock().expect("the changes").push(change);
    }
}

#[test]
fn the_watchers_thread_never_waits_for_the_engine_and_what_it_drops_is_walked_again() {
    let engine = Arc::new(Held::default());
    let relay = relay(
        Arc::clone(&engine) as Arc<dyn ChangeSink>,
        vec![std::path::PathBuf::from("/home/a")],
    )
    .expect("the relay");
    let began = std::time::Instant::now();
    for i in 0..RELAYED + 100 {
        relay.emit(Change::Rescan {
            path: format!("/home/a/{i}"),
        });
    }
    assert!(
        began.elapsed() < std::time::Duration::from_secs(5),
        "the watcher's thread waited for an engine that takes nothing"
    );
    *engine.open.lock().expect("the gate") = true;
    engine.turned.notify_all();
    drop(relay);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let got = engine.got.lock().expect("the changes");
        if got
            .iter()
            .any(|c| matches!(c, Change::Rescan { path } if path == "/home/a"))
        {
            break;
        }
        drop(got);
        assert!(
            std::time::Instant::now() < deadline,
            "nothing asked for the roots again"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
