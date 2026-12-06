//! Requests whose wording is a decision: each face asking its own way once let
//! the rail and the count disagree with the list.

use scour_core::FacetBy;
use scour_proto::Request;

/// How many matches a search counts while somebody is typing. At 100,000 `ra`
/// visits 1,208,951 rows (23.1 ms); at a thousand, 35,743 (0.9 ms). A face
/// says `1000+` until [`count_all`] answers.
pub const TYPING_CAP: u32 = 1_000;

/// The rail: kinds and ages in one request, always both. The scan cap follows
/// the groups asked, so kinds alone sample the first 200,000 rows the walk
/// reaches — a rail off by a sixth. The walk is the cost, not the groups.
pub fn rail_facets(query: String) -> Request {
    Request::Facets {
        query,
        by: vec![
            FacetBy::Kind,
            FacetBy::Age {
                edges: scour_ui::bar_edges(),
            },
        ],
    }
}

/// The whole count, whatever it costs: 18 ms of a 37 ms keystroke uncapped,
/// so a face asks for it once the typing stops.
pub fn count_all(query: String) -> Request {
    Request::Count {
        query,
        cap: u32::MAX,
    }
}

/// How many program files `app:` looks at: more than its list shows, so
/// the copies left out still leave it full.
pub const PROGRAMS: u32 = 200;

/// The program files a query names, for `app:`: the query as typed, which the
/// service already reads as program files, newest first. The faces show them
/// among the applications, not as files.
pub fn programs(query: String) -> Request {
    Request::Search {
        query,
        sort: scour_core::SortKey::Modified,
        descending: true,
        page: scour_core::Page {
            offset: 0,
            limit: PROGRAMS,
            count_cap: PROGRAMS,
        },
    }
}

/// The files a [`programs`] answer holds.
pub fn program_paths(answer: scour_proto::Response) -> Vec<std::path::PathBuf> {
    match answer {
        scour_proto::Response::Search(r) => r
            .hits
            .into_iter()
            .filter(|h| !h.is_dir)
            .map(|h| std::path::PathBuf::from(h.path))
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rail_always_asks_for_both_groups() {
        let Request::Facets { by, .. } = rail_facets("a".into()) else {
            panic!("not facets");
        };
        assert!(matches!(by[..], [FacetBy::Kind, FacetBy::Age { .. }]));
    }
}
