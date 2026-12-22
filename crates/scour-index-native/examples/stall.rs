//! What a search waits for behind somebody else's long read. One thread reads
//! the index and stops for a while in the middle, as an export to a client that
//! stopped reading does; another publishes a change ten times a second; the
//! searches between them are timed.
//!
//! `cargo run --release -p scour-index-native --example stall -- DIR` — a copy:
//! it writes. `SECONDS` (5) is how long the reader stops for.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use scour_core::{Change, Entry, EntryId, Index, Meta, Page, ScanRequest, SearchRequest, SourceId};
use scour_index_native::NativeIndex;

fn main() {
    let dir = std::env::args().nth(1).expect("an index directory");
    let stop_for: u64 = std::env::var("SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let index = NativeIndex::open_or_create(std::path::Path::new(&dir)).expect("open");
    let done = AtomicBool::new(false);
    let request = SearchRequest {
        query: scour_query::parse("rapor"),
        sort: scour_core::SortKey::Modified,
        descending: true,
        page: Page {
            offset: 0,
            limit: 40,
            count_cap: 500,
        },
    };
    index.search(&request).expect("warm");
    let mut waits: Vec<f64> = Vec::new();
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut rows = 0u64;
            index
                .scan(
                    &ScanRequest {
                        query: scour_query::parse(""),
                    },
                    &mut |_| {
                        rows += 1;
                        if rows == 1_000 {
                            std::thread::sleep(Duration::from_secs(stop_for));
                        }
                        rows < 2_000
                    },
                )
                .expect("scan");
            done.store(true, Ordering::Release);
        });
        s.spawn(|| {
            let mut n = 0;
            while !done.load(Ordering::Acquire) {
                let path = format!("/stall/{n}.txt");
                let entry = Entry {
                    id: EntryId::path_hash(SourceId(0), &path),
                    path,
                    is_dir: false,
                    meta: Meta::UNKNOWN,
                };
                index
                    .apply(&mut std::iter::once(Change::Upsert(entry)))
                    .expect("apply");
                index.publish().expect("publish");
                n += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        while !done.load(Ordering::Acquire) {
            let began = Instant::now();
            index.search(&request).expect("search");
            waits.push(began.elapsed().as_secs_f64() * 1e3);
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    waits.sort_by(f64::total_cmp);
    let at = |q: f64| waits[((waits.len() - 1) as f64 * q) as usize];
    println!(
        "{} searches: median {:.2} ms, p99 {:.2} ms, worst {:.0} ms",
        waits.len(),
        at(0.5),
        at(0.99),
        at(1.0)
    );
}
