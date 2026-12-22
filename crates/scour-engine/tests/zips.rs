//! Opt-in `zip:` / `inzip:` and `zip:` + `content:` engine integration tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use scour_core::path::from_path;
use scour_core::{
    Caps, ChangeSink, Entry, EntryId, EntrySink, Error, FacetBy, Index, Meta, Page, ReadingStage,
    ScanOptions, ScanReport, SortKey, Source, SourceId, SourceInfo, SourceKind, WatchHandle,
};
use scour_engine::{Engine, EngineOptions};
use scour_index_native::NativeIndex;

#[derive(Debug)]
struct DirSource {
    root: String,
    entries: Vec<Entry>,
}

impl Source for DirSource {
    fn id(&self) -> SourceId {
        SourceId(0)
    }

    fn describe(&self) -> SourceInfo {
        SourceInfo {
            id: SourceId(0),
            name: "test".into(),
            kind: SourceKind::Local,
            roots: vec![self.root.clone()],
            caps: Caps::empty(),
        }
    }

    fn caps(&self) -> Caps {
        Caps::empty()
    }

    fn scan(
        &self,
        _opts: &ScanOptions,
        sink: &mut dyn EntrySink,
    ) -> scour_core::Result<ScanReport> {
        for e in &self.entries {
            if sink.push(e.clone()).is_stop() {
                break;
            }
        }
        Ok(ScanReport {
            entries: self.entries.len() as u64,
            vouched: vec![self.root.clone()],
            ..ScanReport::default()
        })
    }

    fn stat(&self, path: &str) -> scour_core::Result<Entry> {
        self.entries
            .iter()
            .find(|e| e.path == path)
            .cloned()
            .ok_or_else(|| Error::NotFound { path: path.into() })
    }

    fn open(&self, _id: &EntryId) -> scour_core::Result<Box<dyn std::io::Read + Send>> {
        Err(Error::unsupported("no open"))
    }

    fn watch(
        &self,
        _opts: &ScanOptions,
        _sink: Box<dyn ChangeSink>,
    ) -> scour_core::Result<Box<dyn WatchHandle>> {
        Err(Error::unsupported("no watch"))
    }
}

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, data) in entries {
        let off = out.len() as u32;
        let nb = name.as_bytes();
        out.extend_from_slice(
            b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x21\x59\x00\x58\x00\x00\x00\x00",
        );
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(data);

        cd.extend_from_slice(
            b"PK\x01\x02\x14\x00\x14\x00\x00\x00\x00\x00\x21\x59\x00\x58\x00\x00\x00\x00",
        );
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        cd.extend_from_slice(&[0u8; 12]);
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(nb);
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn entry(path: String, is_dir: bool, size: u64, mtime: i64) -> Entry {
    Entry {
        id: EntryId::path_hash(SourceId(0), &path),
        path,
        is_dir,
        meta: Meta {
            size: size as i64,
            mtime,
            ctime: mtime,
            atime: mtime,
            mode: if is_dir { 0o40755 } else { 0o100644 },
            disk: size as i64,
            links: 1,
            ..Meta::UNKNOWN
        },
    }
}

#[test]
fn normal_queries_ignore_zips_while_zip_and_content_queries_search_and_cache_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("files");
    std::fs::create_dir_all(&root).unwrap();

    let disk_txt = root.join("fatura_disk.txt");
    let disk_body = b"Disk uzerindeki kira sozlesmesi metni\n";
    std::fs::write(&disk_txt, disk_body).unwrap();

    let zip_path = root.join("arsiv_2025.zip");
    let zip_bytes = make_zip(&[
        (
            "belgeler/fatura_ocak.txt",
            b"Arsiv icindeki kira sozlesmesi metni\n",
        ),
        ("belgeler/diger.txt", b"Baska bir not\n"),
    ]);
    std::fs::write(&zip_path, &zip_bytes).unwrap();

    let entries = vec![
        entry(from_path(&root), true, 0, 100),
        entry(from_path(&disk_txt), false, disk_body.len() as u64, 200),
        entry(from_path(&zip_path), false, zip_bytes.len() as u64, 300),
    ];
    let index_dir = dir.path().join("idx");
    let index: Arc<dyn Index> = Arc::new(NativeIndex::open_or_create(&index_dir).unwrap());
    let src: Arc<dyn Source> = Arc::new(DirSource {
        root: from_path(&root),
        entries,
    });
    let engine = Engine::new(vec![src], index, EngineOptions::default());
    engine.cache_zips_in(dir.path().join("zip-dirs.zst"));
    engine.cover_then_walk(true).unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while engine.status().entries < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let page = Page {
        offset: 0,
        limit: 50,
        count_cap: 1000,
    };

    // 1. Normal search does NOT look inside .zip archives.
    let normal = engine.search("fatura", SortKey::Path, false, page).unwrap();
    assert_eq!(normal.hits.len(), 1);
    assert!(normal.hits[0].path.ends_with("fatura_disk.txt"));

    // 2. `zip:fatura` and `zip: fatura` return strictly members inside .zip archives.
    for q in ["zip:fatura", "zip: fatura", "inzip: fatura"] {
        let only_zip = engine.search(q, SortKey::Path, false, page).unwrap();
        assert_eq!(only_zip.hits.len(), 1, "{q}");
        assert!(
            only_zip.hits[0]
                .path
                .ends_with("arsiv_2025.zip!/belgeler/fatura_ocak.txt")
        );
    }

    // 3. `withzip: fatura` searches BOTH disk and inside real .zip archives.
    let both = engine
        .search("withzip: fatura", SortKey::Path, false, page)
        .unwrap();
    assert_eq!(both.hits.len(), 2);
    assert!(
        both.hits
            .iter()
            .any(|h| h.path.ends_with("fatura_disk.txt"))
    );
    assert!(
        both.hits
            .iter()
            .any(|h| h.path.ends_with("arsiv_2025.zip!/belgeler/fatura_ocak.txt"))
    );

    // 4. Facets reflect `zip:` member counts.
    let facets = engine.facets("zip:", vec![FacetBy::Kind]).unwrap();
    assert_eq!(facets.total, 3); // 2 files + 1 synthesized folder `belgeler`

    // 5. Normal `content:` without `zip:` does NOT search inside `.zip` archives.
    let mut plain_content;
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        plain_content = engine
            .search("content:\"kira sozlesmesi\"", SortKey::Path, false, page)
            .unwrap();
        if plain_content
            .reading
            .as_ref()
            .is_some_and(|r| r.stage == ReadingStage::Done)
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "timed out waiting for plain content"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(plain_content.hits.len(), 1);
    assert!(plain_content.hits[0].path.ends_with("fatura_disk.txt"));

    // 6. `zip: content:"kira sozlesmesi"` streams `.zip` member hits directly.
    let mut zip_content;
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        zip_content = engine
            .search(
                "zip: content:\"kira sozlesmesi\"",
                SortKey::Path,
                false,
                page,
            )
            .unwrap();
        if zip_content
            .reading
            .as_ref()
            .is_some_and(|r| r.stage == ReadingStage::Done)
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "timed out waiting for zip content stream"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(zip_content.hits.len(), 1);
    assert!(
        zip_content.hits[0]
            .path
            .ends_with("arsiv_2025.zip!/belgeler/fatura_ocak.txt")
            && !zip_content.hits[0].found.is_empty()
    );

    // 7. `withzip: content:"kira sozlesmesi"` streams both disk and .zip hits!
    let mut content_res;
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        content_res = engine
            .search(
                "withzip: content:\"kira sozlesmesi\"",
                SortKey::Path,
                false,
                page,
            )
            .unwrap();
        if content_res
            .reading
            .as_ref()
            .is_some_and(|r| r.stage == ReadingStage::Done)
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "timed out waiting for withzip content stream"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(content_res.hits.len(), 2);
    assert!(
        content_res
            .hits
            .iter()
            .any(|h| h.path.ends_with("fatura_disk.txt") && !h.found.is_empty())
    );
    assert!(content_res.hits.iter().any(|h| {
        h.path.ends_with("arsiv_2025.zip!/belgeler/fatura_ocak.txt") && !h.found.is_empty()
    }));
}
