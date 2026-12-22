//! Whose files an index holds, folder by folder, and what asking costs.
//!
//! `cargo run --release -p scour-index-native --example own <index-dir> [depth] [query]`
//! With a query, the folders it finds that are not somebody's own.

use scour_core::{Ast, Index, Match, Page, ScanRequest, SearchRequest, SortKey};
use std::collections::HashMap;
use std::time::Instant;

fn main() {
    let dir = std::env::args().nth(1).expect("index dir");
    let depth: usize = std::env::args()
        .nth(2)
        .and_then(|d| d.parse().ok())
        .unwrap_or(4);
    let index =
        scour_index_native::NativeIndex::open_or_create(std::path::Path::new(&dir)).expect("open");
    if let Some(q) = std::env::args().nth(3) {
        let mut in_folders: HashMap<String, (u64, String)> = HashMap::new();
        let query = scour_query::parse(&q).whose(false);
        let mut left = |hit: &scour_core::Hit| {
            let at: Vec<&str> = hit.path.splitn(depth + 2, '/').collect();
            let at = at[..at.len().min(depth + 1)].join("/");
            let kept = in_folders.entry(at).or_insert((0, hit.path.clone()));
            kept.0 += 1;
            true
        };
        index.scan(&ScanRequest { query }, &mut left).expect("scan");
        let mut by: Vec<_> = in_folders.into_values().collect();
        by.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        for (n, one) in by.iter().take(40) {
            println!("{n:>9}  {one}");
        }
        return;
    }
    let at = Instant::now();
    let query = Ast::default().whose(true);
    let page = Page {
        offset: 0,
        limit: 1,
        count_cap: 1,
    };
    let first = SearchRequest {
        query,
        sort: SortKey::Modified,
        descending: true,
        page,
    };
    index.search(&first).expect("search");
    println!("the folders read once: {:.1?}", at.elapsed());
    let mut folders: HashMap<String, [u64; 2]> = HashMap::new();
    let mut all = [0u64; 2];
    for own in [false, true] {
        let query = Ast::default().whose(own);
        index
            .scan(&ScanRequest { query }, &mut |hit| {
                let own_by_path = scour_core::is_own(&hit.path);
                assert_eq!(own_by_path, own, "{}", hit.path);
                let at: Vec<&str> = hit.path.splitn(depth + 2, '/').collect();
                let at = at[..at.len().min(depth + 1)].join("/");
                folders.entry(at).or_default()[usize::from(own)] += 1;
                all[usize::from(own)] += 1;
                true
            })
            .expect("scan");
    }
    println!("own {}  the rest {}", all[1], all[0]);
    for own in [1, 0] {
        println!("--- {}", ["the rest", "own"][own]);
        let mut by: Vec<_> = folders.iter().filter(|(_, n)| n[own] > 0).collect();
        by.sort_by_key(|(_, n)| std::cmp::Reverse(n[own]));
        for (at, n) in by.iter().take(28) {
            println!("{:>9} {:>9}  {at}", n[own], n[1 - own]);
        }
    }

    let ask = |q: &str, own: Option<bool>, sort, limit, count_cap| {
        let mut query = scour_query::parse(q);
        if let Some(own) = own {
            query = query.whose(own);
        }
        assert!(
            !query
                .matches()
                .any(|m| matches!(m, Match::ContentContains(_)))
        );
        let mut best = f64::MAX;
        let mut total = 0;
        for _ in 0..15 {
            let page = Page {
                offset: 0,
                limit,
                count_cap,
            };
            let request = SearchRequest {
                query: query.clone(),
                sort,
                descending: true,
                page,
            };
            let at = Instant::now();
            total = index.search(&request).expect("search").total;
            best = best.min(at.elapsed().as_secs_f64() * 1e3);
        }
        (best, total)
    };
    println!("--- ms, best of 15: whole system, own, what own leaves out (to 1,000)");
    for q in [
        "",
        "a",
        "rapor",
        "fatura",
        "config",
        "ext:pdf",
        "kind:image",
        "dm:7d",
        "readme",
    ] {
        for sort in [SortKey::Relevance, SortKey::Modified] {
            let whole = ask(q, None, sort, 200, 10_000);
            let own = ask(q, Some(true), sort, 200, 10_000);
            let rest = ask(q, Some(false), SortKey::Modified, 0, 1_000);
            println!(
                "{q:>10} {sort:?}: {:.2} ({})  {:.2} ({})  {:.2} ({})",
                whole.0, whole.1, own.0, own.1, rest.0, rest.1
            );
        }
    }
}
