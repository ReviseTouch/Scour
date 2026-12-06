//! What the narrowing line asks the service, as facet questions of one walk,
//! and how its size chips are read back out of the bands.

use scour_core::{Facet, FacetBy, FacetResponse};

/// The age chips' edges, in days: the last day, week, month and year.
pub const AGES: [u32; 4] = [1, 7, 30, 365];

/// The size chips' edges in bytes, as `size:` reads their terms: `<100kb` is at
/// most 102,399 bytes, `>1mb` is past 1,048,576.
pub const SIZE_EDGES: [u64; 4] = [100 * 1024 - 1, 1 << 20, 100 << 20, 1 << 30];

/// Which bands a chip adds up: those up to an edge, or those past one.
#[derive(Debug, Clone, Copy)]
pub enum Side {
    UpTo(usize),
    Past(usize),
}

/// The size chips: the term a press writes, the msgid naming it, and its bands.
pub const SIZE_CHIPS: [(&str, &str, Side); 4] = [
    ("<100kb", "under 100 KB", Side::UpTo(0)),
    (">1mb", "over 1 MB", Side::Past(1)),
    (">100mb", "over 100 MB", Side::Past(2)),
    (">1gb", "over 1 GB", Side::Past(3)),
];

/// Above this a chip is left out, as the count each chip once had stopped here.
const COUNT_CAP: u64 = 1_000_000;

/// The line's questions, all of them answered by one walk.
pub fn groups() -> Vec<FacetBy> {
    vec![
        FacetBy::Kind,
        FacetBy::Ext { top: 6 },
        FacetBy::Age {
            edges: AGES.to_vec(),
        },
        FacetBy::Size {
            edges: SIZE_EDGES.to_vec(),
        },
    ]
}

/// The age group asked with exactly these edges: the rail's and the line's
/// can come back in one reply.
pub fn ages<'a>(f: &'a FacetResponse, edges: &[u32]) -> &'a [Facet] {
    f.groups
        .iter()
        .find(|g| matches!(&g.by, FacetBy::Age { edges: e } if e == edges))
        .map_or(&[], |g| g.facets.as_slice())
}

/// What each size chip would leave, `None` where the reply has no size bands.
pub fn size_counts(f: &FacetResponse) -> [Option<u64>; 4] {
    let Some(bands) = f
        .groups
        .iter()
        .find(|g| matches!(&g.by, FacetBy::Size { edges } if edges == &SIZE_EDGES))
    else {
        return [None; 4];
    };
    let band = |i: usize| {
        let key = SIZE_EDGES
            .get(i)
            .map_or_else(|| "larger".to_owned(), u64::to_string);
        bands
            .facets
            .iter()
            .find(|x| x.key == key)
            .map_or(0, |x| x.count)
    };
    SIZE_CHIPS.map(|(_, _, side)| {
        let n: u64 = match side {
            Side::UpTo(edge) => (0..=edge).map(band).sum(),
            Side::Past(edge) => (edge + 1..=SIZE_EDGES.len()).map(band).sum(),
        };
        Some(if n > COUNT_CAP { 0 } else { n })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{Cmp, FacetGroup, Match};

    /// The edges are the parser's numbers: a chip counts what its term finds.
    #[test]
    fn the_edges_are_where_the_chip_terms_cut() {
        for (term, _, side) in SIZE_CHIPS {
            let ast = scour_query::parse(&format!("size:{term}"));
            let Match::Size(cmp, value) = ast.groups[0].alts[0].1.clone() else {
                panic!("{term} is not a size term");
            };
            match (side, cmp) {
                (Side::UpTo(e), Cmp::Lt) => assert_eq!(SIZE_EDGES[e] as i64, value - 1, "{term}"),
                (Side::Past(e), Cmp::Gt) => assert_eq!(SIZE_EDGES[e] as i64, value, "{term}"),
                other => panic!("{term} reads as {other:?}"),
            }
        }
    }

    #[test]
    fn a_chip_adds_up_its_bands_and_leaves_out_what_a_count_capped() {
        let facet = |key: &str, count| Facet {
            key: key.into(),
            count,
        };
        let reply = FacetResponse {
            groups: vec![FacetGroup {
                by: FacetBy::Size {
                    edges: SIZE_EDGES.to_vec(),
                },
                facets: vec![
                    facet("102399", 2_000_000),
                    facet("1048576", 5),
                    facet("104857600", 7),
                    facet("1073741824", 3),
                    facet("larger", 1),
                ],
            }],
            ..FacetResponse::default()
        };
        assert_eq!(size_counts(&reply), [Some(0), Some(11), Some(4), Some(1)]);
        assert_eq!(size_counts(&FacetResponse::default()), [None; 4]);
    }
}
