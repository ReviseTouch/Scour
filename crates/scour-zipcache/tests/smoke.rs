//! End-to-end tests for `scour-zipcache`: Central Directory caching, mtime
//! invalidation, `zstd` persistence, masquerading package rejection, metadata
//! evaluation, streaming deflate content matching, and `Texts` document caching.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use scour_core::{SourceId, path::from_path};
use scour_grep::{Budget, Doc, DocText, Expr, Ground, Medium, Needle, Options, Texts};
use scour_query::parse_at;
use scour_zipcache::{Candidate, MemberEval, ZipCache, ZipFile, scan_candidates};

/// Minimal valid ZIP builder (supports stored method 0 and raw deflate method 8).
fn make_zip(entries: &[(&str, u16, &[u8])]) -> Vec<u8> {
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write as _;

    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, method, data) in entries {
        let comp: Vec<u8> = if method == 8 {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        } else {
            data.to_vec()
        };
        let local_off = out.len() as u32;
        let nb = name.as_bytes();
        // Local file header
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0x5800_5921u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&comp);

        // Central directory header
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0x5800_5921u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(nb);
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn ground_for(dir: &Path) -> Ground {
    Ground::of([(dir.to_path_buf(), None, Medium::Solid)])
}

#[test]
fn caches_once_persists_with_zstd_and_reuses_without_reopening_zip() {
    let dir = tempfile::tempdir().unwrap();
    let zip_os = dir.path().join("2024_yedek.zip");
    let bytes = make_zip(&[
        ("faturalar/mart_fatura.pdf", 8, b"%PDF-1.4 fake"),
        (
            "notlar/kira_sozlesmesi.txt",
            8,
            b"Istanbul kira bedeli 25000 TL\n",
        ),
        ("__MACOSX/._mart_fatura.pdf", 0, b"junk"),
        ("node_modules/pkg/index.js", 0, b"junk"),
    ]);
    std::fs::write(&zip_os, &bytes).unwrap();
    let zf = ZipFile {
        source: SourceId(1),
        path: from_path(&zip_os),
        size: bytes.len() as u64,
        mtime: 1_750_000_000,
    };
    let snap = dir.path().join("zip-dirs.zst");
    let ground = ground_for(dir.path());

    let cache = ZipCache::new();
    cache.attach(snap.clone());
    let loaded = cache.load_many(std::slice::from_ref(&zf), &ground);
    assert_eq!(loaded.len(), 1);
    // 2 real files + 2 synthesized folders (`faturalar`, `notlar`); noise skipped.
    assert_eq!(loaded[0].1.members.len(), 4);
    cache.flush();
    assert!(snap.is_file());

    // Delete the underlying .zip to prove a second cache instance serves from zstd snapshot!
    std::fs::remove_file(&zip_os).unwrap();
    let reopened = ZipCache::new();
    reopened.attach(snap);
    let from_snap = reopened.load_many(std::slice::from_ref(&zf), &ground);
    assert_eq!(from_snap.len(), 1);
    assert_eq!(from_snap[0].1.members.len(), 4);

    let eval = MemberEval::compile(&parse_at("zip: fatura ext:pdf", 1_800_000_000)).unwrap();
    let hits: Vec<_> = from_snap[0]
        .1
        .members
        .iter()
        .filter_map(|m| eval.test(&zf, &from_snap[0].1, m))
        .collect();
    assert_eq!(hits.len(), 1);
    assert!(
        hits[0]
            .path
            .ends_with("2024_yedek.zip!/faturalar/mart_fatura.pdf")
    );

    // Changing mtime invalidates the cached snapshot entry.
    let changed = ZipFile {
        mtime: zf.mtime + 10,
        ..zf
    };
    assert!(reopened.load_many(&[changed], &ground).is_empty());
}

#[test]
fn skips_renamed_apk_and_docx_masquerading_as_zip() {
    let dir = tempfile::tempdir().unwrap();
    let apk_zip = dir.path().join("fake_app.zip");
    let bytes = make_zip(&[
        ("AndroidManifest.xml", 0, b"bin"),
        ("classes.dex", 0, b"dex"),
    ]);
    std::fs::write(&apk_zip, &bytes).unwrap();
    let zf = ZipFile {
        source: SourceId(0),
        path: from_path(&apk_zip),
        size: bytes.len() as u64,
        mtime: 100,
    };
    let cache = ZipCache::new();
    let got = cache.load_many(&[zf], &ground_for(dir.path()));
    assert!(got.is_empty(), "masquerading APK must not expose internals");
}

#[derive(Default)]
struct MemoryTexts {
    reads: AtomicUsize,
    store: Mutex<HashMap<String, DocText>>,
}

impl Texts for MemoryTexts {
    fn kept(&self, doc: &Doc<'_>) -> Option<DocText> {
        self.store
            .lock()
            .get(&doc.path.to_string_lossy().into_owned())
            .cloned()
    }

    fn keep(&self, doc: &Doc<'_>, text: &DocText) {
        self.store
            .lock()
            .insert(doc.path.to_string_lossy().into_owned(), text.clone());
    }

    fn read(&self, doc: &Doc<'_>, bytes: &[u8]) -> DocText {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let text = DocText::Words(String::from_utf8_lossy(bytes).into_owned());
        self.keep(doc, &text);
        text
    }
}

#[test]
fn streams_deflate_text_and_caches_nested_documents_across_searches() {
    let dir = tempfile::tempdir().unwrap();
    let inner_docx = make_zip(&[
        ("[Content_Types].xml", 0, b"<Types/>"),
        (
            "word/document.xml",
            8,
            b"<w:document><w:p><w:t>Tahliye taahhutnamesi Ankara</w:t></w:p></w:document>",
        ),
    ]);
    let outer_bytes = make_zip(&[
        (
            "notlar/toplanti.txt",
            8,
            "Birinci satır\nİstanbul kira sözleşmesi ve tahliye şartları\nÜçüncü satır\n"
                .as_bytes(),
        ),
        ("ekler/dilekce.docx", 8, &inner_docx),
        ("ekler/karar.pdf", 8, b"Yargitay tahliye karari 2026"),
    ]);
    let zip_os = dir.path().join("dava.zip");
    std::fs::write(&zip_os, &outer_bytes).unwrap();
    let zf = ZipFile {
        source: SourceId(0),
        path: from_path(&zip_os),
        size: outer_bytes.len() as u64,
        mtime: 500,
    };
    let ground = ground_for(dir.path());
    let cache = ZipCache::new();
    let loaded = cache.load_many(std::slice::from_ref(&zf), &ground);
    let cz = &loaded[0].1;
    let eval = MemberEval::compile(&parse_at("inzip: file:", 0)).unwrap();
    let candidates: Vec<Candidate> = cz
        .members
        .iter()
        .filter_map(|m| {
            let hit = eval.test(&zf, cz, m)?;
            Some(Candidate {
                zip_path: zf.path.clone(),
                hit,
                inner: cz.inner_path(m).to_owned(),
                encrypted: m.encrypted,
                method: m.method,
                comp_size: m.comp_size,
                uncomp_size: m.uncomp_size,
                local_offset: m.local_offset,
            })
        })
        .collect();
    assert_eq!(candidates.len(), 3);

    let texts = Arc::new(MemoryTexts::default());
    let expr = Expr::new(&Needle::Text("tahliye".into()), false).unwrap();
    let opts = Options {
        hits_per_file: 3,
        ..Options::default()
    };
    let (settled, hits) = scan_candidates(
        &expr,
        &opts,
        &ground,
        None,
        Some(texts.clone()),
        &Budget::unlimited(),
        &candidates,
    );
    assert_eq!(settled, 3);
    assert_eq!(
        hits.len(),
        3,
        "txt, nested docx, and pdf all hold 'tahliye'"
    );
    assert_eq!(texts.reads.load(Ordering::SeqCst), 1);

    // One that says it opens to a byte is measured by what it takes.
    let mut lying = candidates
        .iter()
        .find(|c| c.inner.ends_with(".txt"))
        .cloned()
        .unwrap();
    lying.uncomp_size = 1;
    for (most, read) in [(lying.comp_size, 1), (lying.comp_size - 1, 0)] {
        let opts = Options {
            max_size: most,
            ..opts.clone()
        };
        let only = std::slice::from_ref(&lying);
        let no_bound = Budget::unlimited();
        let (_, hits) = scan_candidates(&expr, &opts, &ground, None, None, &no_bound, only);
        assert_eq!(hits.len(), read, "at most {most}");
    }

    // Delete the .zip on disk: the second document search for `.docx` and `.pdf`
    // answers entirely from `Texts::kept` without touching `dava.zip`!
    std::fs::remove_file(&zip_os).unwrap();
    let doc_only: Vec<Candidate> = candidates
        .into_iter()
        .filter(|c| !c.inner.ends_with(".txt"))
        .collect();
    let (settled2, hits2) = scan_candidates(
        &expr,
        &opts,
        &ground,
        None,
        Some(texts.clone()),
        &Budget::unlimited(),
        &doc_only,
    );
    assert_eq!(settled2, 2);
    assert_eq!(hits2.len(), 2);
    assert_eq!(
        texts.reads.load(Ordering::SeqCst),
        1,
        "pdf was not extracted twice"
    );
}
