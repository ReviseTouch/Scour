//! What one settled query costs the service in the window: asked as before —
//! the rail's facets, the narrowing line's facets and its four size counts —
//! and as one walk. The two alternate, warm, and their answers are compared.
//! Use a copy — opening takes the writer lock:
//!
//!   cargo run --release -p scour-index-native --example settlecost -- /var/tmp/idx/native 8

use std::time::Instant;

use scour_core::{Facet, FacetBy, FacetRequest, FacetResponse, Index, Page, SearchRequest};
use scour_index_native::NativeIndex;

/// The rail's ribbon, `scour_ui::bar_edges()`.
const BAR: [u32; 24] = [
    8, 17, 27, 38, 50, 63, 78, 94, 111, 131, 152, 175, 201, 230, 261, 295, 333, 375, 421, 471, 527,
    588, 656, 730,
];
const AGES: [u32; 4] = [1, 7, 30, 365];
const SIZE_TERMS: [&str; 4] = ["<100kb", ">1mb", ">100mb", ">1gb"];
const SIZE_EDGES: [u64; 4] = [100 * 1024 - 1, 1 << 20, 100 << 20, 1 << 30];
const COUNT_CAP: u32 = 1_000_000;

/// What the window draws from either way: kinds, ribbon, extensions, age
/// chips, size chips.
#[derive(Debug, PartialEq)]
struct Drawn {
    kinds: Vec<Facet>,
    ribbon: Vec<Facet>,
    exts: Vec<Facet>,
    ages: Vec<Facet>,
    sizes: [u64; 4],
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .ok_or("usage: settlecost <index copy> [rounds]")?;
    let rounds: usize = args.next().map_or(Ok(8), |n| n.parse())?;
    let index = NativeIndex::open_or_create(std::path::Path::new(&dir))?;
    for q in ["", "a", "rapor", "ext:pdf", "pdf 2025"] {
        let (old, new) = (before(&index, q)?, merged(&index, q)?);
        // Ages are counted against the clock, which moves between the two.
        let total = |f: &[Facet]| f.iter().map(|x| x.count).sum::<u64>();
        assert_eq!(
            (
                &old.kinds,
                &old.exts,
                old.sizes,
                total(&old.ribbon),
                total(&old.ages)
            ),
            (
                &new.kinds,
                &new.exts,
                new.sizes,
                total(&new.ribbon),
                total(&new.ages)
            ),
            "the two ways disagree on {q:?}"
        );
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..rounds {
            a.push(cost(|| before(&index, q).map(drop))?);
            b.push(cost(|| merged(&index, q).map(drop))?);
        }
        let wins = a.iter().zip(&b).filter(|(x, y)| y.0 < x.0).count();
        eprintln!(
            "{:12} before cpu {:7.1} ms wall {:7.1} · one walk cpu {:7.1} ms wall {:7.1} · faster {wins}/{rounds}",
            format!("{q:?}"),
            median(a.iter().map(|c| c.0)),
            median(a.iter().map(|c| c.1)),
            median(b.iter().map(|c| c.0)),
            median(b.iter().map(|c| c.1)),
        );
    }
    Ok(())
}

/// Asked as the window asked until now: three requests and four counts.
fn before(index: &NativeIndex, q: &str) -> scour_core::Result<Drawn> {
    let rail = facets(index, q, vec![FacetBy::Kind, bar()])?;
    let line = facets(
        index,
        q,
        vec![
            FacetBy::Kind,
            FacetBy::Ext { top: 6 },
            FacetBy::Age {
                edges: AGES.to_vec(),
            },
        ],
    )?;
    let mut sizes = [0; 4];
    for (n, term) in sizes.iter_mut().zip(SIZE_TERMS) {
        let r = index.search(&SearchRequest {
            query: scour_query::parse(&format!("{q} size:{term}")),
            page: Page {
                offset: 0,
                limit: 0,
                count_cap: COUNT_CAP,
            },
            ..Default::default()
        })?;
        *n = if r.capped { 0 } else { r.total };
    }
    Ok(Drawn {
        kinds: group(&rail, |b| matches!(b, FacetBy::Kind)),
        ribbon: group(
            &rail,
            |b| matches!(b, FacetBy::Age { edges } if edges[..] == BAR),
        ),
        exts: group(&line, |b| matches!(b, FacetBy::Ext { .. })),
        ages: group(
            &line,
            |b| matches!(b, FacetBy::Age { edges } if edges[..] == AGES),
        ),
        sizes,
    })
}

/// Asked as one walk: the rail's request with the line's questions added.
fn merged(index: &NativeIndex, q: &str) -> scour_core::Result<Drawn> {
    let f = facets(
        index,
        q,
        vec![
            FacetBy::Kind,
            bar(),
            FacetBy::Ext { top: 6 },
            FacetBy::Age {
                edges: AGES.to_vec(),
            },
            FacetBy::Size {
                edges: SIZE_EDGES.to_vec(),
            },
        ],
    )?;
    let bands = group(&f, |b| matches!(b, FacetBy::Size { .. }));
    let band = |i: usize| {
        let key = SIZE_EDGES
            .get(i)
            .map_or_else(|| "larger".to_owned(), u64::to_string);
        bands.iter().find(|x| x.key == key).map_or(0, |x| x.count)
    };
    let sum = |r: std::ops::RangeInclusive<usize>| {
        let n: u64 = r.map(band).sum();
        if n > u64::from(COUNT_CAP) { 0 } else { n }
    };
    Ok(Drawn {
        kinds: group(&f, |b| matches!(b, FacetBy::Kind)),
        ribbon: group(
            &f,
            |b| matches!(b, FacetBy::Age { edges } if edges[..] == BAR),
        ),
        exts: group(&f, |b| matches!(b, FacetBy::Ext { .. })),
        ages: group(
            &f,
            |b| matches!(b, FacetBy::Age { edges } if edges[..] == AGES),
        ),
        sizes: [sum(0..=0), sum(2..=4), sum(3..=4), sum(4..=4)],
    })
}

fn bar() -> FacetBy {
    FacetBy::Age {
        edges: BAR.to_vec(),
    }
}

fn facets(index: &NativeIndex, q: &str, by: Vec<FacetBy>) -> scour_core::Result<FacetResponse> {
    index.facets(&FacetRequest {
        query: scour_query::parse(q),
        by,
    })
}

fn group(f: &FacetResponse, by: impl Fn(&FacetBy) -> bool) -> Vec<Facet> {
    f.groups
        .iter()
        .find(|g| by(&g.by))
        .map(|g| g.facets.clone())
        .unwrap_or_default()
}

/// Processor and wall milliseconds of one run, every thread counted.
fn cost(run: impl FnOnce() -> scour_core::Result<()>) -> scour_core::Result<(f64, f64)> {
    let (cpu, wall) = (cpu_ms(), Instant::now());
    run()?;
    Ok((cpu_ms() - cpu, wall.elapsed().as_secs_f64() * 1_000.0))
}

/// User and system time of the whole process, from `/proc/self/stat`, in
/// milliseconds; ticks are 10 ms, so a run is a sum over several.
fn cpu_ms() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = stat.rsplit(')').next().unwrap_or_default();
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let tick = |i: usize| {
        fields
            .get(i)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    (tick(11) + tick(12)) * 10.0
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = values.collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}
