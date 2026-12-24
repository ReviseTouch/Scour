//! How well a name answers the words typed, for ordering by relevance.

use super::*;

/// How well a name answers the terms that were typed — the one sort that is a
/// property of the *query*. The weights are ordered, not tuned: each rung is
/// worth more than everything below it can add up to.
///
/// * the name without its extension is the term — `main.rs` for `main`
/// * the whole name is the term
/// * the name starts with it — `main_window.rs`
/// * it starts a word inside the name — `my-main.rs`, but not `domain.rs`
/// * anything else that matched at all
///
/// A stem match outranks an exact name, which filled the page with
/// `.git/refs/heads/main` and `android/src/main`. Then shorter names, then
/// `steps` — [`crate::dirs::steps_of`] — without which 88 of the first two
/// hundred results were caches against 48 of the user's own work. Both are
/// bounded to rows the name already ties: 255 for a name and sixty steps at
/// [`STEP`], against a rung gap of 900.
pub(super) fn relevance(name: &[u8], terms: &[Needle], steps: u8) -> i64 {
    relevance_from(name, terms, i64::MIN, || steps).unwrap_or(0)
}

/// What a name earns for where it holds a term.
const STEM: i64 = 4000;
const WHOLE: i64 = 3000;
const START: i64 = 2000;
const WORD: i64 = 1000;
const WITHIN: i64 = 100;

/// [`relevance`] for a page whose worst row scored `floor`: `None` for a name
/// sure to score less. With a page of names that start with `a` in hand, the
/// others are asked for their first letter and nothing more.
#[inline]
pub(super) fn relevance_from(
    name: &[u8],
    terms: &[Needle],
    floor: i64,
    steps: impl FnOnce() -> u8,
) -> Option<i64> {
    if terms.is_empty() {
        return Some(0);
    }
    let length = name.len().min(255) as i64;
    let mut best = 0i64;
    for t in terms.iter().map(Needle::folded) {
        if !t.is_empty() && name.starts_with(t) {
            best = best.max(match name.get(t.len()) {
                // `main` in `main.rs`: someone named a file after this.
                Some(b'.') if !name[t.len() + 1..].contains(&b'.') => STEM,
                None => WHOLE,
                _ => START,
            });
        }
    }
    if best == 0 {
        if WORD - length < floor {
            return None;
        }
        best = within(name, terms);
    }
    // 255 characters of name and 480 of distance work against it, and neither
    // can overturn a rung: the narrowest gap between rungs is 900.
    let near = best - length;
    (near >= floor).then(|| near - i64::from(steps()) * STEP)
}

/// The rung of a name that starts with none of the terms.
fn within(name: &[u8], terms: &[Needle]) -> i64 {
    let mut best = 0i64;
    for t in terms.iter().filter(|t| !t.folded().is_empty()) {
        best = best.max(match t.place_in(name) {
            Some(at) if at > 0 && !name[at - 1].is_ascii_alphanumeric() => WORD,
            Some(_) => WITHIN,
            None => 0,
        });
    }
    best
}

#[cfg(test)]
mod relevance_tests {
    use super::{Needle, relevance, relevance_from};

    fn score(name: &str, term: &str) -> i64 {
        at(name, term, 0)
    }

    /// The same, for a name that many steps from home.
    pub(super) fn at(name: &str, term: &str, steps: u8) -> i64 {
        relevance(name.as_bytes(), &[Needle::new(term)], steps)
    }

    #[test]
    fn a_file_named_after_the_term_beats_a_folder_that_merely_is_it() {
        // Ranking the exact name highest filled the page with
        // `.git/refs/heads/main` and a hundred `android/src/main` directories.
        assert!(score("main.rs", "main") > score("main", "main"));
        assert!(score("main", "main") > score("main_window.rs", "main"));
    }

    #[test]
    fn a_word_boundary_beats_the_middle_of_a_word() {
        assert!(score("my-main.rs", "main") > score("domain.rs", "main"));
    }

    #[test]
    fn the_shorter_of_two_equal_matches_wins() {
        assert!(score("main.rs", "main") > score("mainly-about-something.rs", "main"));
    }

    #[test]
    fn length_never_overturns_a_rung() {
        // 900 is the narrowest gap between rungs and a name is capped at 255,
        // so no amount of length can promote a weaker match.
        let long_stem = format!("{}.rs", "main");
        let short_prefix = "mainx";
        assert!(score(&long_stem, "main") > score(short_prefix, "main"));
    }

    #[test]
    fn a_query_with_no_terms_scores_everything_alike() {
        assert_eq!(relevance(b"anything.txt", &[], 40), 0);
    }

    #[test]
    fn a_floor_drops_only_what_scores_below_it() {
        let terms = [Needle::new("ma"), Needle::new("in")];
        for name in ["main.rs", "ma", "ma.in", "in.ma.rs", "a-main", "domain.rs"] {
            for steps in [0, 9] {
                let score = relevance(name.as_bytes(), &terms, steps);
                for floor in (score - 1200..=score + 1200).step_by(8) {
                    let got = relevance_from(name.as_bytes(), &terms, floor, || steps);
                    match got {
                        Some(got) => assert_eq!(got, score, "{name} at {floor}"),
                        None => assert!(score < floor, "{name} dropped at {floor}"),
                    }
                }
            }
        }
    }

    #[test]
    fn the_nearer_of_two_equal_names_wins() {
        // `~/Projeler/x/src/main.rs` against the same name buried in a cache.
        assert!(at("main.rs", "main", 5) > at("main.rs", "main", 12));
    }

    #[test]
    fn distance_never_overturns_a_rung() {
        // The bound at the narrowest gap there is: a word boundary is 1000 and
        // the middle of a word is 100. A match on the boundary, as far away as
        // the table records and with the whole length penalty, still wins.
        let far_and_long = format!("my-main{}.rs", "x".repeat(250));
        assert!(at("my-main.rs", "main", 60) > at("domain.rs", "main", 0));
        assert!(at(&far_and_long, "main", 60) > at("domain.rs", "main", 0));
    }
}
