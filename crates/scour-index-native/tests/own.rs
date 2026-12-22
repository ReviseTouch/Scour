//! Whose a file is, asked of the index and checked against the rule of a whole
//! path: `scour_core::is_own` by itself, and [`scour_mock::brute_force`] in a query.

use scour_core::{
    Change, Entry, EntryId, Index, Meta, Page, SearchRequest, SortKey, SourceId, is_own,
};
use scour_index_native::NativeIndex;
use scour_mock::brute_force;
use scour_query::parse_at;

const NOW: i64 = 1_785_000_000;

const DIRS: &[&str] = &[
    "/",
    "/etc",
    "/usr/share/doc",
    "/home/u",
    "/home/u/.config/app",
    "/home/u/Belgeler",
    "/home/u/Belgeler-eski",
    "/home/u/Belgeler/Şirket",
    "/home/u/Projeler/web/node_modules",
    "/home/u/Projeler/web/node_modules/lodash/lib",
    "/home/u/Projeler/web/node_modülés",
    "/home/u/Projeler/arac/target",
    "/home/u/Projeler/arac/target/debug/deps",
    "/home/u/Projeler/arac/target/notlar",
    "/Users/u/Library/Caches/x",
    "/Users/u/Library/Mobile Documents/com~apple~CloudDocs/İş",
    "/Users/u/Desktop",
    "/Users/u/Pictures/Fotoğraflar.photoslibrary/originals/0",
    "/Volumes/Yedek/Users/u/Documents",
    "/run/media/u/USB/tatil",
    "/mnt/win/Windows/System32",
    "/mnt/win/Users/u/Documents",
    "/storage/emulated/0/Android/data/com.x/files",
    "/storage/emulated/0/Android/media/com.x/files",
    "C:/Windows/System32",
    "C:/Users/u/AppData/Local/x",
    "C:/Users/u/Documents",
];

const NAMES: &[&str] = &[
    "rapor.pdf",
    "Rapor İki.DOCX",
    ".gizli",
    "~$rapor.docx",
    "Thumbs.db",
    // Its marks set aside it is the one above, and it is somebody's.
    "Thümbs.db",
    "main.o",
    "main.rs",
    "Uygulama.app",
    "bin",
    "target",
    "NODE_MODULES",
];

fn corpus() -> Vec<Entry> {
    let mut entries = Vec::new();
    for (d, dir) in DIRS.iter().enumerate() {
        for (n, name) in NAMES.iter().enumerate() {
            let i = (d * NAMES.len() + n) as i64;
            entries.push(Entry {
                id: EntryId::inode(SourceId(0), 1, i as u64 + 1),
                path: format!("{}/{name}", dir.trim_end_matches('/')),
                is_dir: !name.contains('.'),
                meta: Meta {
                    mtime: NOW - (i * 37) % 101 * 3_600,
                    size: i * 100,
                    ..Meta::UNKNOWN
                },
            });
        }
    }
    entries
}

fn indexed(entries: &[Entry], chunk: usize) -> (tempfile::TempDir, NativeIndex) {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("create");
    for part in entries.chunks(chunk) {
        let mut it = part.iter().cloned().map(Change::Upsert);
        index.apply(&mut it).expect("apply");
        index.commit().expect("commit");
    }
    (tmp, index)
}

fn found(index: &NativeIndex, q: &str, sort: SortKey) -> (Vec<String>, u64) {
    let page = Page {
        offset: 0,
        limit: 1_000,
        count_cap: 1_000_000,
    };
    let got = index
        .search(&SearchRequest {
            query: parse_at(q, NOW),
            sort,
            descending: true,
            page,
        })
        .expect("search");
    (got.hits.into_iter().map(|h| h.path).collect(), got.total)
}

#[test]
fn the_index_and_the_rule_of_a_path_agree_on_every_file() {
    let entries = corpus();
    // One segment, and many small ones: a folder table begins again in each.
    for chunk in [entries.len(), 17] {
        let (_tmp, index) = indexed(&entries, chunk);
        for (q, own) in [("mine:", true), ("!mine:", false)] {
            let (mut got, total) = found(&index, q, SortKey::Modified);
            let mut want: Vec<String> = entries
                .iter()
                .map(|e| e.path.clone())
                .filter(|p| is_own(p) == own)
                .collect();
            got.sort();
            want.sort();
            assert!(want.len() > 40, "both halves hold something: {q}");
            assert_eq!(got, want, "{q} in segments of {chunk}");
            assert_eq!(total, want.len() as u64);
        }
    }
}

#[test]
fn beside_other_terms_it_matches_brute_force_in_every_order() {
    let entries = corpus();
    let (_tmp, index) = indexed(&entries, 90);
    for q in [
        "mine: rapor",
        "!mine: rapor",
        "mine:rapor",
        "mine: thumbs",
        "mine: ext:rs;o",
        "mine: folder:",
        "mine: | ext:o",
        "mine: under:/home/u",
        "!mine: under:/home/u",
        "mine: size:>10kb !rapor",
        "all: rapor",
        "all:rapor",
    ] {
        for sort in [SortKey::Modified, SortKey::Name, SortKey::Size] {
            let want: Vec<String> =
                brute_force(&entries, &parse_at(q, NOW), sort, true, usize::MAX)
                    .into_iter()
                    .map(|h| h.path)
                    .collect();
            assert!(!want.is_empty(), "{q} finds something");
            let (got, total) = found(&index, q, sort);
            assert_eq!(got, want, "{q} by {sort:?}");
            assert_eq!(total, want.len() as u64);
        }
    }
}
