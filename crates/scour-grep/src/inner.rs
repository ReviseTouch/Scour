//! The letters a match of an expression must hold, wherever in it they are:
//! `[a-z]+_unchecked` holds `_unchecked`, and a line without it needs no
//! reading by the expression.

use regex_syntax::hir::literal::{Extractor, Seq};
use regex_syntax::hir::{Hir, HirKind};

/// Shorter than this is on nearly every line.
const SHORTEST: usize = 3;
/// More alternatives than this are not searched for at once.
const MOST: usize = 64;
/// Parts of one expression tried as the beginning of the letters.
const PARTS: usize = 64;

/// Strings of which every match of `hir` holds one. None when there are no
/// such strings worth looking for, or when every match begins with one: the
/// expression engine looks for those itself.
pub(crate) fn inner_literals(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    if beginnings(hir).is_some() {
        return None;
    }
    held(hir)
}

fn held(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    if let Some(found) = beginnings(hir) {
        return Some(found);
    }
    match hir.kind() {
        HirKind::Capture(capture) => held(&capture.sub),
        HirKind::Repetition(rep) if rep.min > 0 => held(&rep.sub),
        HirKind::Alternation(branches) => {
            let mut all = Vec::new();
            for branch in branches {
                all.extend(held(branch)?);
            }
            (all.len() <= MOST).then_some(all)
        }
        HirKind::Concat(parts) => (0..parts.len().min(PARTS))
            .flat_map(|i| {
                let rest = Hir::concat(parts[i..].to_vec());
                [beginnings(&rest), held(&parts[i])]
            })
            .flatten()
            .max_by_key(|found| (shortest(found), std::cmp::Reverse(found.len()))),
        _ => None,
    }
}

/// Strings of which every match of `hir` begins with one.
fn beginnings(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    let mut seq: Seq = Extractor::new().extract(hir);
    seq.optimize_for_prefix_by_preference();
    let found: Vec<Vec<u8>> = seq
        .literals()?
        .iter()
        .map(|literal| literal.as_bytes().to_vec())
        .collect();
    let good = !found.is_empty() && found.len() <= MOST && shortest(&found) >= SHORTEST;
    good.then_some(found)
}

fn shortest(found: &[Vec<u8>]) -> usize {
    found.iter().map(Vec::len).min().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pattern: &str) -> Option<Vec<String>> {
        let hir = regex_syntax::parse(pattern).unwrap();
        let found = inner_literals(&hir)?;
        Some(
            found
                .into_iter()
                .map(|l| String::from_utf8(l).unwrap())
                .collect(),
        )
    }

    #[test]
    fn letters_inside_an_expression_are_found() {
        let one = |s: &str| Some(vec![s.to_owned()]);
        assert_eq!(of(r"\w+_unchecked\b"), one("_unchecked"));
        assert_eq!(of(r"\w+(?:\s+(return))+;"), one("return"));
        assert_eq!(
            of(r"\w+(?:first|second)\w*"),
            Some(vec!["first".into(), "second".into()])
        );
        assert_eq!(
            of(r"\d+ apples|[a-f]+ pears"),
            Some(vec![" apples".into(), " pears".into()])
        );
    }

    #[test]
    fn what_a_match_may_lack_is_not_asked_for() {
        assert_eq!(of(r"\w+(?:return)?;"), None);
        assert_eq!(of(r"\w+(?:return)*"), None);
        assert_eq!(of(r"\d+ apples|[a-f]+"), None);
        assert_eq!(of(r"\w{5}\s+\w{5}"), None);
        // The engine's own search is for what a match begins with.
        assert_eq!(of(r"return\s+\w+"), None);
    }
}
