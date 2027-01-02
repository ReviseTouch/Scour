//! Which files hold the same bytes is read as the person asking, or not at all:
//! a service that reads as the system would answer about anybody's files.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use scour_core::{
    Caps, ChangeSink, Entry, EntryId, EntrySink, Error, Meta, Result, ScanOptions, ScanReport,
    Source, SourceId, SourceInfo, SourceKind, WatchHandle,
};
use scour_dupes::{Certainty, Options, Verdict};
use scour_engine::{Engine, EngineOptions};
use scour_index_native::NativeIndex;

/// The files of one real folder.
#[derive(Debug)]
struct Folder(std::path::PathBuf);

impl Folder {
    fn path(&self, name: &str) -> String {
        let at = if name.is_empty() {
            self.0.clone()
        } else {
            self.0.join(name)
        };
        scour_core::path::normalise(&at.to_string_lossy())
    }
}

impl Source for Folder {
    fn id(&self) -> SourceId {
        SourceId(0)
    }
    fn describe(&self) -> SourceInfo {
        SourceInfo {
            id: self.id(),
            name: "folder".into(),
            kind: SourceKind::Local,
            roots: vec![self.path("")],
            caps: Caps::empty(),
        }
    }
    fn caps(&self) -> Caps {
        Caps::empty()
    }
    fn scan(&self, _: &ScanOptions, sink: &mut dyn EntrySink) -> Result<ScanReport> {
        for file in std::fs::read_dir(&self.0).expect("folder").flatten() {
            let path = self.path(&file.file_name().to_string_lossy());
            let _ = sink.push(Entry {
                id: EntryId::path_hash(SourceId(0), &path),
                path,
                is_dir: false,
                meta: Meta {
                    size: file.metadata().expect("size").len() as i64,
                    ..Meta::UNKNOWN
                },
            });
        }
        Ok(ScanReport {
            entries: 3,
            // The walk reached everything: one that did not is begun again.
            vouched: vec![String::new()],
            ..ScanReport::default()
        })
    }
    fn watch(&self, _: &ScanOptions, _: Box<dyn ChangeSink>) -> Result<Box<dyn WatchHandle>> {
        Err(Error::unsupported("watch"))
    }
    fn open(&self, _: &EntryId) -> Result<Box<dyn Read + Send>> {
        Err(Error::unsupported("open"))
    }
    fn stat(&self, path: &str) -> Result<Entry> {
        Err(Error::NotFound { path: path.into() })
    }
}

#[test]
fn alike_files_are_read_as_the_asker_and_never_without_them() {
    let (files, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for (name, text) in [("one", "same"), ("two", "same"), ("three", "else")] {
        std::fs::write(files.path().join(name), text).unwrap();
    }
    let folder = Arc::new(Folder(files.path().to_path_buf()));
    let engine = Engine::new(
        vec![folder.clone()],
        Arc::new(NativeIndex::open_or_create(index.path()).expect("index")),
        EngineOptions {
            commit_interval: Duration::from_millis(50),
            ..EngineOptions::default()
        },
    );
    let asked = Options {
        min_size: 1,
        ..Options::default()
    };
    engine.rescan(None).expect("walk");
    let since = Instant::now();
    while engine.duplicates("", &asked).expect("answer").candidates < 3 {
        assert!(since.elapsed() < Duration::from_secs(20), "never walked");
        std::thread::sleep(Duration::from_millis(20));
    }

    let became = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&became);
    engine.read_files_as(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(None)
    }));
    let found = engine.duplicates("", &asked).expect("answer");
    assert_eq!(found.groups[0].certainty, Certainty::Content);
    assert_eq!(found.groups[0].paths.len(), 2);
    let copies = engine.copies(&folder.path("one"), 4, true).expect("answer");
    assert!(copies.verdicts.contains(&Verdict::Same), "{copies:?}");
    assert_eq!(became.load(Ordering::Relaxed), 2, "each reading, once");

    engine.read_files_as(Arc::new(|| Err(())));
    let found = engine.duplicates("", &asked).expect("answer");
    assert_eq!((found.read, found.proven), (0, 0));
    assert_eq!(found.groups[0].certainty, Certainty::Size);
    assert_eq!(found.groups[0].paths.len(), 3, "what the index says alone");
    let copies = engine.copies(&folder.path("one"), 4, true).expect("answer");
    assert_eq!(copies.verdicts, [Verdict::Unreadable; 2]);
    engine.shutdown();
}
