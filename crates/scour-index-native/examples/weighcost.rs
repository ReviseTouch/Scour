//! What the questions that read every row cost: the folder table a page with a
//! folder in it needs, the rail's counts, and the disk usage report.
//!
//! `cargo run --release -p scour-index-native --example weighcost -- DIR [FOLDER]`

use std::time::Instant;

use scour_core::{FacetBy, FacetRequest, Index, UsageRequest};
use scour_index_native::NativeIndex;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("an index directory");
    let folder = args.next().unwrap_or_default();
    let index = NativeIndex::open_or_create(std::path::Path::new(&dir)).expect("open");
    let time = |what: &str, ask: &dyn Fn() -> String| {
        let mut times: Vec<f64> = Vec::new();
        let mut answer = String::new();
        for _ in 0..6 {
            let began = Instant::now();
            answer = ask();
            times.push(began.elapsed().as_secs_f64() * 1e3);
        }
        times[1..].sort_by(f64::total_cmp);
        println!(
            "{:8.1} ms (best {:.1})  {what}  {answer}",
            times[3], times[1]
        );
    };
    time("folder table, built", &|| {
        index.release_memory(false);
        format!(
            "{:?}",
            index
                .subtree_sizes(&["/".into(), folder.clone()])
                .expect("sizes")
        )
    });
    time("kinds and ages", &|| {
        let by = vec![
            FacetBy::Kind,
            FacetBy::Age {
                edges: vec![1, 7, 30, 365],
            },
        ];
        let query = scour_query::parse("");
        let found = index.facets(&FacetRequest { query, by }).expect("facets");
        format!("{} {:?}", found.total, found.groups[1].facets.first())
    });
    for (what, path) in [
        ("usage, all", String::new()),
        ("usage, folder", folder.clone()),
    ] {
        time(what, &|| {
            let query = scour_query::parse("");
            let request = UsageRequest {
                path: path.clone(),
                top: 10,
                query,
            };
            let found = index.usage(&request).expect("usage");
            format!("{:?} {}", found.root, found.child_count)
        });
    }
}
