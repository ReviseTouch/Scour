//! What scrolling costs deep in a filtered result: consecutive pages of a
//! query, each timed, with a digest so two builds can be compared.
//!
//! `cargo run --release -p scour-index-native --example pagecost -- DIR < queries`
//! — each line `sort direction offset query`; twenty pages of 200 from there.

use std::hash::{Hash, Hasher};
use std::io::BufRead;
use std::time::Instant;

use scour_core::{Index, Page, SearchRequest};
use scour_index_native::NativeIndex;

fn main() {
    let dir = std::env::args().nth(1).expect("an index directory");
    let index = NativeIndex::open_or_create(std::path::Path::new(&dir)).expect("open");
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("a line");
        let mut parts = line.splitn(4, ' ');
        let (Some(sort), Some(direction), Some(offset)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let query = parts.next().unwrap_or("");
        let offset: u32 = offset.parse().expect("an offset");
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        let mut times: Vec<f64> = Vec::new();
        let mut total = 0;
        for page in 0..20 {
            let request = SearchRequest {
                query: scour_query::parse(query),
                sort: scour_core::SortKey::named(sort).expect("a sort key"),
                descending: direction == "desc",
                page: Page {
                    offset: offset + page * 200,
                    limit: 200,
                    count_cap: u32::MAX,
                },
            };
            let began = Instant::now();
            let found = index.search(&request).expect("search");
            times.push(began.elapsed().as_secs_f64() * 1e3);
            total = found.total;
            for hit in &found.hits {
                hit.path.hash(&mut digest);
            }
        }
        let first = times[0];
        times[1..].sort_by(f64::total_cmp);
        println!(
            "first {first:7.2} ms, then median {:7.2} worst {:7.2}  {total:>8} rows {:016x}  {line}",
            times[10],
            times[19],
            digest.finish(),
        );
    }
}
