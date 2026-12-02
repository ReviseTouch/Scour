//! What the engine says a folder is missing: its owner's answer without what
//! another source holds, and the roots themselves when the folder is above them.

use std::io::Read;
use std::sync::Arc;

use scour_core::{
    Caps, ChangeSink, Coverage, Entry, EntryId, EntrySink, Error, LeftOut, ScanOptions, ScanReport,
    Source, SourceId, SourceInfo, SourceKind, WatchHandle, under,
};
use scour_engine::{Engine, EngineOptions};
use scour_index_native::NativeIndex;

/// A source that leaves out every folder of `gone` at or under what it is asked
/// about, by the first rule it is handed.
#[derive(Debug)]
struct Disk {
    id: u32,
    root: &'static str,
    gone: &'static [&'static str],
}

impl Source for Disk {
    fn id(&self) -> SourceId {
        SourceId(self.id)
    }
    fn describe(&self) -> SourceInfo {
        SourceInfo {
            id: SourceId(self.id),
            name: format!("disk-{}", self.id),
            kind: SourceKind::Local,
            roots: vec![self.root.into()],
            caps: Caps::empty(),
        }
    }
    fn caps(&self) -> Caps {
        Caps::empty()
    }
    fn scan(&self, _: &ScanOptions, _: &mut dyn EntrySink) -> scour_core::Result<ScanReport> {
        Ok(ScanReport::default())
    }
    fn left_out(&self, opts: &ScanOptions, path: &str) -> Vec<LeftOut> {
        self.gone
            .iter()
            .filter(|gone| under(gone, path))
            .map(|gone| LeftOut {
                path: (*gone).into(),
                rule: opts.exclude_dirs[0].clone(),
                partly: false,
            })
            .collect()
    }
    fn watch(
        &self,
        _: &ScanOptions,
        _: Box<dyn ChangeSink>,
    ) -> scour_core::Result<Box<dyn WatchHandle>> {
        Err(Error::unsupported("watch"))
    }
    fn open(&self, _: &EntryId) -> scour_core::Result<Box<dyn Read + Send>> {
        Err(Error::unsupported("open"))
    }
    fn stat(&self, path: &str) -> scour_core::Result<Entry> {
        Err(Error::NotFound { path: path.into() })
    }
}

/// A home with a cache in it, and a project that is a source of its own inside it.
fn asked(path: &str) -> Coverage {
    let dir = tempfile::tempdir().expect("temp");
    let index = Arc::new(NativeIndex::open_or_create(dir.path()).expect("index"));
    let home = Arc::new(Disk {
        id: 0,
        root: "/home/u",
        gone: &["/home/u/.cache", "/home/u/proj"],
    });
    let proj = Arc::new(Disk {
        id: 1,
        root: "/home/u/proj/",
        gone: &[],
    });
    let engine = Engine::new(
        vec![home, proj],
        index,
        EngineOptions {
            scan: ScanOptions {
                exclude_dirs: vec![".cache".into(), ".cache".into(), "target".into()],
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let said = engine.coverage(path);
    engine.shutdown();
    said
}

fn cache() -> LeftOut {
    LeftOut {
        path: "/home/u/.cache".into(),
        rule: ".cache".into(),
        partly: false,
    }
}

#[test]
fn a_folder_inside_a_root_names_what_its_owner_leaves_out() {
    let c = asked("/home/u/");
    assert!(c.held);
    assert_eq!(c.scope, None);
    assert_eq!(
        c.inside,
        [cache()],
        "`proj` is another source's to hold, not a gap"
    );
    assert_eq!(c.names, [".cache", "target"], "each rule once");
}

#[test]
fn a_folder_that_is_itself_left_out_is_the_scope_and_not_something_inside_it() {
    let c = asked("/home/u/.cache");
    assert_eq!((c.held, c.scope, c.inside), (true, Some(cache()), vec![]));
}

#[test]
fn a_folder_above_the_roots_is_answered_root_by_root() {
    let c = asked("/");
    assert!(!c.held);
    assert_eq!(c.roots, ["/home/u", "/home/u/proj"]);
    assert_eq!(c.inside, [cache()]);
}

#[test]
fn a_folder_no_source_reaches_has_no_roots_and_no_rules_to_speak_of() {
    assert_eq!(asked("/root"), Coverage::default());
}
