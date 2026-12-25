//! Counting what a query names by kind, extension, folder and age.

use super::tally::{self, Asked, Count};
use super::*;

use crate::search::Segment;
use scour_core::{FacetBy, Kind};
use std::collections::HashMap;

/// How many rows a facet count will look at before it answers approximately.
/// A facet is a sidebar, not a result. Nobody waits for it.
const FACET_SCAN_CAP: usize = 200_000;

/// …except a distribution, which has to see everything. Rows are stored newest
/// first, so a cap takes a prefix rather than a sample, and a capped histogram
/// of ages says "today" whatever was asked.
const AGE_SCAN_CAP: usize = usize::MAX;

/// The counts by key, as the answer names them: a kind by its token — not its
/// label, which a rail turns into a `kind:` term and which translates — and a
/// band by its edge, or `older` / `larger`. Only what was seen.
fn keyed(count: Count, by: &FacetBy) -> HashMap<String, u64> {
    match (count, by) {
        (Count::Keyed(map), _) => map,
        (Count::Kinds(n), _) => {
            let mut map = HashMap::new();
            for (value, &count) in n.iter().enumerate() {
                if count > 0 {
                    let kind = Kind::from_u8(value as u8).unwrap_or(Kind::File);
                    *map.entry(kind.token().to_owned()).or_default() += count;
                }
            }
            map
        }
        (Count::Bands(n), FacetBy::Age { edges }) => {
            banded(&n, |band| edges.get(band).map(u32::to_string), "older")
        }
        (Count::Bands(n), FacetBy::Size { edges }) => {
            banded(&n, |band| edges.get(band).map(u64::to_string), "larger")
        }
        (Count::Bands(_), _) => HashMap::new(),
    }
}

/// Bands keyed by their edge, the one past the last by `past`; empty ones left out.
fn banded(n: &[u64], edge: impl Fn(usize) -> Option<String>, past: &str) -> HashMap<String, u64> {
    n.iter()
        .enumerate()
        .filter(|&(_, &count)| count > 0)
        .map(|(band, &count)| (edge(band).unwrap_or_else(|| past.to_owned()), count))
        .collect()
}

/// The spellings of one segment's rows, for a pass that asks in row order.
#[derive(Default)]
pub(super) struct Spelled(crate::spelling::Reader);

impl Spelled {
    /// The row's name as it is spelled, or nothing for a row to skip.
    pub(super) fn of<'r>(&'r mut self, seg: &Segment<'r>, row: usize) -> Option<&'r str> {
        self.0.read(&seg.names, row)
    }
}

impl NativeIndex {
    /// The body of [`Index::facets`].
    pub(super) fn count_facets(&self, req: &FacetRequest) -> Result<FacetResponse> {
        let started = Instant::now();
        let inner = self.snapshot();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // The most demanding question decides, because they share the walk: a
        // distribution cannot be sampled, so it makes a top-ten exact too.
        let cap = if req
            .by
            .iter()
            .any(|b| matches!(b, FacetBy::Age { .. } | FacetBy::Size { .. }))
        {
            AGE_SCAN_CAP
        } else {
            FACET_SCAN_CAP
        };
        let mut seen = 0usize;
        let mut counts: Vec<Count> = req.by.iter().map(Count::of).collect();
        for live in &inner.segments {
            let seg = live.view()?;
            let plan = Plan::compile(&req.query, &seg)?;
            let doomed = Doomed::new(&seg, &inner.hidden_prefixes);
            let asked = Asked {
                by: &req.by,
                now,
                room: if cap == AGE_SCAN_CAP { cap } else { cap - seen },
            };
            let found = tally::count(live, &seg, &plan, &doomed, &asked);
            seen += found.seen;
            for (all, some) in counts.iter_mut().zip(found.counts) {
                all.add(some);
            }
            if seen >= cap {
                break;
            }
        }

        let groups: Vec<scour_core::FacetGroup> = req
            .by
            .iter()
            .zip(counts)
            .map(|(by, count)| {
                let top = match by {
                    FacetBy::Kind => 16,
                    FacetBy::Ext { top } | FacetBy::Dir { top, .. } => (*top).max(1) as usize,
                    // Every band, or the chart has holes in it.
                    FacetBy::Age { edges } => edges.len() + 1,
                    FacetBy::Size { edges } => edges.len() + 1,
                };
                let mut facets: Vec<Facet> = keyed(count, by)
                    .into_iter()
                    .map(|(key, count)| Facet { key, count })
                    .collect();
                facets.sort_unstable_by(|a, b| b.count.cmp(&a.count).then(a.key.cmp(&b.key)));
                facets.truncate(top);
                scour_core::FacetGroup {
                    by: by.clone(),
                    facets,
                }
            })
            .collect();

        Ok(FacetResponse {
            // The first group, flat, so a caller that asked one question does
            // not have to unwrap a list to read its answer.
            facets: groups.first().map(|g| g.facets.clone()).unwrap_or_default(),
            by: groups.first().map(|g| g.by.clone()).unwrap_or_default(),
            total: seen as u64,
            groups,
            capped: seen >= cap,
            took_us: started.elapsed().as_micros() as u64,
            // The index is handed a parsed query and never sees the text.
            // Stamped by the engine on the way out.
            misread: Vec::new(),
        })
    }
}
