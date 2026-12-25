//! Readers, writers and folds side by side: none waits for another, and each
//! sees one whole state.

use super::fold::FoldGate;
use super::tests::*;
use super::*;
use scour_core::{Change, Index, Maintenance, Page, ScanRequest, SearchRequest, SortKey};

/// A reader stopped in the middle of a scan — an export to a client that
/// stopped reading — holds up neither a publish nor the searches behind it.
#[test]
fn a_stopped_scan_holds_up_nobody() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = std::sync::Arc::new(NativeIndex::open_or_create(tmp.path()).expect("open"));
    commit_rows(
        &index,
        (0..50).map(|n| row(0, &format!("/w/{n:03}.txt"), n)),
    );
    let (reached, at) = std::sync::mpsc::channel();
    let (go, resume) = std::sync::mpsc::channel::<()>();
    let reading = std::sync::Arc::clone(&index);
    let reader = std::thread::spawn(move || {
        let mut read = 0;
        reading
            .scan(
                &ScanRequest {
                    query: scour_query::parse(""),
                },
                &mut |_| {
                    if read == 0 {
                        reached.send(()).expect("tell");
                        resume.recv().expect("resume");
                    }
                    read += 1;
                    true
                },
            )
            .expect("scan");
        read
    });
    at.recv().expect("reader started");
    let (done, finished) = std::sync::mpsc::channel();
    let writing = std::sync::Arc::clone(&index);
    std::thread::spawn(move || {
        publish_rows(&writing, [row(0, "/w/new.txt", 99)]);
        let _ = done.send(paths(&writing).len());
    });
    let seen = finished.recv_timeout(std::time::Duration::from_secs(20));
    go.send(()).expect("let the reader go");
    assert_eq!(seen, Ok(51), "the publish waited for the reader");
    assert_eq!(
        reader.join().expect("reader"),
        50,
        "one state, start to end"
    );
}

/// What dies while a fold is built is dead in what it publishes, at once and
/// after a crash, and the fold is kept: a busy machine would never finish one.
#[test]
fn a_fold_is_kept_when_rows_die_under_it() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = two_segment_index(tmp.path());
    let gate = std::sync::Arc::new(FoldGate::new());
    index.gate_next_fold(std::sync::Arc::clone(&gate));
    let worker = std::sync::Arc::clone(&index);
    let folding = std::thread::spawn(move || worker.maintain(Maintenance::Rebuild));
    gate.snapshot_ready.wait();
    let before = paths(&index).len();
    let changed = index
        .apply(&mut std::iter::once(Change::RemoveSubtree {
            path: "/w/victim.txt".into(),
        }))
        .and_then(|_| index.publish());
    gate.resume.wait();
    changed.expect("concurrent removal");
    folding.join().expect("fold thread").expect("rebuild");
    assert_eq!(index.stats().expect("stats").segments, 1, "folded into one");
    assert_eq!(paths(&index).len(), before - 1);
    // Another look at the files as they are, with nothing closed or committed.
    let copy = tempfile::tempdir().expect("tmpdir");
    for file in std::fs::read_dir(tmp.path()).expect("read dir") {
        let file = file.expect("entry");
        if file.file_type().expect("type").is_file() {
            std::fs::copy(file.path(), copy.path().join(file.file_name())).expect("copy");
        }
    }
    let after_crash = NativeIndex::open_or_create(copy.path()).expect("open the copy");
    assert!(!paths(&after_crash).contains(&"/w/victim.txt".to_owned()));
}

fn page(index: &NativeIndex, query: &str, sort: SortKey, descending: bool, at: u32) -> Vec<String> {
    let request = SearchRequest {
        query: scour_query::parse(query),
        sort,
        descending,
        page: Page::new(at, 40),
    };
    let found = index.search(&request).expect("search");
    found.hits.into_iter().map(|h| h.path).collect()
}

/// Deep pages read the rows kept from the page before; every change between two
/// of them has to show, and none may answer for another query or order.
#[test]
fn kept_rows_answer_only_for_what_they_were_made_of() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("open");
    let name = |n: i64| {
        format!(
            "/w/d{}/{}-{n:06}.txt",
            n % 7,
            if n % 3 == 0 { "ab" } else { "cd" }
        )
    };
    commit_rows(&index, (0..90_000).map(|n| row(0, &name(n), n)));
    let orders = [
        (SortKey::Modified, true),
        (SortKey::Name, false),
        (SortKey::Path, true),
        (SortKey::Size, true),
        (SortKey::Size, false),
    ];
    // The whole answer walked from the top, for each order, against deep pages.
    let check = |index: &NativeIndex| {
        for query in ["cd", "ab"] {
            for (sort, descending) in orders {
                let mut rows: Vec<(String, i64)> = Vec::new();
                index
                    .scan(
                        &ScanRequest {
                            query: scour_query::parse(query),
                        },
                        &mut |e| {
                            rows.push((e.path.clone(), e.meta.size));
                            true
                        },
                    )
                    .expect("scan");
                match sort {
                    SortKey::Path => rows.sort(),
                    SortKey::Name => {
                        rows.sort_by(|a, b| a.0.rsplit('/').next().cmp(&b.0.rsplit('/').next()))
                    }
                    _ => rows.sort_by_key(|r| r.1),
                }
                if descending {
                    rows.reverse();
                }
                for at in [20_000usize, 20_040, 9_000] {
                    let want: Vec<String> = rows[at..at + 40].iter().map(|r| r.0.clone()).collect();
                    let got = page(index, query, sort, descending, at as u32);
                    assert_eq!(got, want, "{query} by {sort:?} {descending} at {at}");
                }
            }
        }
    };
    check(&index);
    let gone = (30_000..30_500).map(|n| Change::RemoveSubtree { path: name(n) });
    index
        .apply(&mut gone.collect::<Vec<_>>().into_iter())
        .expect("remove");
    check(&index);
    index.publish().expect("publish");
    check(&index);
    publish_rows(&index, (90_000..90_300).map(|n| row(0, &name(n), n)));
    check(&index);
    index.release_memory(false);
    index.maintain(Maintenance::Rebuild).expect("rebuild");
    check(&index);
}

/// A release while a page is in use keeps the folders' sums it reads and lets
/// the rest of the tables go; one no folder was asked about since keeps none.
#[test]
fn a_release_keeps_the_sums_of_a_page_in_use() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("open");
    let folder = |n: i64| Entry {
        is_dir: true,
        ..row(0, &format!("/w/d{n}"), 4_096)
    };
    commit_rows(&index, (0..9).map(folder));
    commit_rows(
        &index,
        (0..500).map(|n| Entry {
            meta: scour_core::Meta {
                disk: n * 512,
                ..row(0, "/", n).meta
            },
            ..row(0, &format!("/w/d{}/{n}.txt", n % 9), n)
        }),
    );
    let asked = ["/w".to_owned(), "/w/d3".to_owned()];
    let held = || index.sizes.read().bytes();
    let weighed = index.subtree_sizes(&asked).expect("sizes");
    assert!(weighed[1].is_some_and(|(disk, files)| disk > 0 && files > 50));
    let sums = held();
    let by_size = page(&index, "", SortKey::Size, true, 0);
    assert!(held() > sums, "an order by size reads the rows' totals");

    index.release_memory(true);
    assert_eq!(held(), sums, "the sums and nothing else");
    assert_eq!(index.subtree_sizes(&asked).expect("sizes"), weighed);
    assert_eq!(page(&index, "", SortKey::Size, true, 0), by_size);
    index.release_memory(true);
    assert_eq!(held(), sums, "asked about since");
    index.release_memory(true);
    assert_eq!(held(), 0, "and not since then");
    assert_eq!(index.subtree_sizes(&asked).expect("sizes"), weighed);
    index.release_memory(false);
    assert_eq!(held(), 0, "nobody is reading");
}

/// A segment built with the lock let go, and one of its rows written again and
/// another removed by a buffer that overflowed meanwhile: when it lands, neither
/// comes back.
#[test]
fn what_changes_under_a_build_is_changed_when_it_lands() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("open");
    let rows = (0..3).map(|n| Change::Upsert(row(0, &format!("/w/{n}"), n)));
    index
        .apply(&mut rows.collect::<Vec<_>>().into_iter())
        .expect("apply");
    let (pending, airborne) = {
        let mut inner = index.writing();
        let pending = index
            .flush_prepare(&mut inner, false, false)
            .expect("prepare");
        let (number, _, staged) = pending.staged.as_ref().expect("staged");
        let airborne = index.depart(*number, staged);
        (pending, airborne)
    };
    let (number, generation, staged) = pending.staged.expect("staged");
    let mut live =
        Live::from_bytes(number, generation, crate::build::build(&staged)).expect("build");
    let changes = vec![
        Change::Upsert(row(0, "/w/0", 77)),
        Change::RemoveSubtree {
            path: "/w/1".into(),
        },
    ];
    index.apply(&mut changes.into_iter()).expect("apply");
    index.flush(&mut index.writing()).expect("flush");
    {
        let mut inner = index.writing();
        assert!(airborne.land(&mut live).expect("land"));
        inner.segments.push(live);
        inner.unwritten.insert(number);
    }
    assert_eq!(paths(&index), ["/w/0", "/w/2"]);
    assert_eq!(hits(&index).iter().map(|h| h.meta.size).max(), Some(77));
}

/// Many threads writing the same few files' rows, publishing, committing and
/// merging at once leave one row a file, whoever was last.
#[test]
fn threads_writing_the_same_files_leave_one_row_each() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("open");
    std::thread::scope(|scope| {
        for t in 0..4i64 {
            let index = &index;
            scope.spawn(move || {
                for round in 0..20i64 {
                    let rows = (0..40).map(|n| row(0, &format!("/w/{n:02}"), round * 10 + t));
                    match (t, round % 7) {
                        (0, 6) => {
                            index.maintain(Maintenance::Compact).expect("compact");
                        }
                        (1, _) => commit_rows(index, rows),
                        _ => publish_rows(index, rows),
                    }
                }
            });
        }
    });
    index.commit().expect("commit");
    let want: Vec<String> = (0..40).map(|n| format!("/w/{n:02}")).collect();
    assert_eq!(paths(&index), want);
    drop(index);
    let reopened = NativeIndex::open_or_create(tmp.path()).expect("reopen");
    assert_eq!(paths(&reopened), want);
}

/// A batch that removes a path and then brings it back shows it, and one the
/// other way round does not.
#[test]
fn removals_of_one_batch_keep_their_order() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let index = NativeIndex::open_or_create(tmp.path()).expect("open");
    commit_rows(&index, (0..4).map(|n| row(0, &format!("/w/{n}"), n)));
    let remove = |path: &str| Change::RemoveSubtree { path: path.into() };
    let batch = vec![
        remove("/w/0"),
        Change::Upsert(row(0, "/w/0", 50)),
        Change::Upsert(row(0, "/w/1", 51)),
        remove("/w/1"),
        remove("/w/2/"),
    ];
    index.apply(&mut batch.into_iter()).expect("apply");
    assert!(
        !paths(&index).contains(&"/w/2".to_owned()),
        "hidden at once"
    );
    index.publish().expect("publish");
    assert_eq!(paths(&index), ["/w/0", "/w/3"]);
}

/// A part of a segment that went missing is a damaged index, which the service
/// sets aside and builds again; reported as anything else it never started.
#[test]
fn a_missing_part_is_a_damaged_index() {
    for part in [0usize, 5] {
        let tmp = tempfile::tempdir().expect("tmpdir");
        drop(two_segment_index(tmp.path()));
        let files = segment_files(tmp.path());
        let kept = |f: &&String| !f.ends_with("order");
        let gone = files.iter().filter(kept).nth(part).expect("a part");
        std::fs::remove_file(tmp.path().join(gone)).expect("remove");
        let error = NativeIndex::open_or_create(tmp.path()).expect_err("damaged");
        assert!(
            matches!(error, Error::IndexCorrupt { .. }),
            "{gone}: {error}"
        );
    }
}
