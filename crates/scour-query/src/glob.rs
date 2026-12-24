//! Wildcard matching, anchored end to end.
//!
//! `*.rs` matches `main.rs` and not `main.rst`; a pattern with no wildcard is an
//! exact-name test, not a substring one. Callers pass case-folded input — this
//! compares what it is given, so every index answers the question the same way.

/// Does `text` match `pattern`, where `*` is any run and `?` is one character?
///
/// Iterative with backtracking: a user pattern like `*a*a*a*a*b` against a long
/// run of `a` blows a recursive matcher's stack. Bytes are compared, a letter of
/// two being the same two on either side, so nothing is copied for a name.
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0usize, 0usize);
    // What comes after the last `*`, and where the run it stands for ends.
    let mut star: Option<(usize, usize)> = None;

    while ti < t.len() {
        match p.get(pi) {
            Some(b'*') => {
                pi += 1;
                if pi == p.len() {
                    return true;
                }
                star = Some((pi, ti));
            }
            // A whole character, however long, and never the rest of one.
            Some(b'?') if begins_a_character(t[ti]) => {
                pi += 1;
                ti += 1;
                while ti < t.len() && !begins_a_character(t[ti]) {
                    ti += 1;
                }
            }
            Some(&c) if c == t[ti] => {
                pi += 1;
                ti += 1;
            }
            _ => match &mut star {
                // Give the last `*` one more byte and try again.
                Some((after, end)) => {
                    *end += 1;
                    (pi, ti) = (*after, *end);
                }
                None => return false,
            },
        }
    }
    // Trailing `*`s may still match the empty rest.
    p[pi..].iter().all(|&c| c == b'*')
}

fn begins_a_character(byte: u8) -> bool {
    byte & 0xC0 != 0x80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_anchored() {
        assert!(glob_matches("*.rs", "main.rs"));
        assert!(
            !glob_matches("*.rs", "main.rst"),
            "a pattern matches the whole name"
        );
        assert!(!glob_matches("*.rs", "rs.main"));
        assert!(glob_matches("main*", "main.rs"));
        assert!(glob_matches("*main*", "src.main.rs"));
    }

    #[test]
    fn single_character_wildcard() {
        assert!(glob_matches("a?c", "abc"));
        assert!(!glob_matches("a?c", "ac"));
        assert!(!glob_matches("a?c", "abbc"));
    }

    #[test]
    fn no_wildcard_is_an_exact_test() {
        assert!(glob_matches("main.rs", "main.rs"));
        assert!(!glob_matches("main", "main.rs"));
    }

    #[test]
    fn stars_collapse_and_match_nothing() {
        assert!(glob_matches("*", ""));
        assert!(glob_matches("***", "anything"));
        assert!(glob_matches("a**b", "ab"));
        assert!(glob_matches("", ""));
        assert!(!glob_matches("", "a"));
    }

    #[test]
    fn backtracking_terminates_on_a_pathological_pattern() {
        // A recursive matcher would recurse ~2^n here.
        let text = "a".repeat(64);
        assert!(!glob_matches("*a*a*a*a*a*a*b", &text));
        assert!(glob_matches("*a*a*a*a*a*a*a", &text));
    }

    /// The rule as it reads, a character at a time.
    fn by_the_rule(pattern: &[char], text: &[char]) -> bool {
        match (pattern, text) {
            ([], text) => text.is_empty(),
            (['*', rest @ ..], text) => (0..=text.len()).any(|n| by_the_rule(rest, &text[n..])),
            (['?', rest @ ..], [_, text @ ..]) => by_the_rule(rest, text),
            ([c, rest @ ..], [t, text @ ..]) => c == t && by_the_rule(rest, text),
            _ => false,
        }
    }

    /// Every pattern and text of a few letters, among them two that begin with
    /// the same byte, two that end with the same one, and the wildcards.
    #[test]
    fn every_short_pattern_agrees_with_the_rule() {
        let words = |letters: &[char], most: usize| {
            let mut all: Vec<Vec<char>> = vec![Vec::new()];
            let mut last = 0;
            for _ in 0..most {
                let longer: Vec<Vec<char>> = all[last..]
                    .iter()
                    .flat_map(|w| letters.iter().map(|&c| [&w[..], &[c]].concat()))
                    .collect();
                last = all.len();
                all.extend(longer);
            }
            all
        };
        let texts = words(&['a', '\u{15f}', '\u{15e}', '\u{11f}', '*'], 4);
        for pattern in words(&['a', '\u{15f}', '\u{11f}', '*', '?'], 4) {
            let p: String = pattern.iter().collect();
            for text in &texts {
                let t: String = text.iter().collect();
                let expected = by_the_rule(&pattern, text);
                assert_eq!(glob_matches(&p, &t), expected, "{p:?} of {t:?}");
            }
        }
    }

    #[test]
    fn matching_is_by_character_not_by_byte() {
        // 'ş' is two bytes; `?` must consume the letter, not half of it.
        assert!(glob_matches("ç?lış*", "çalışkan"));
        assert!(glob_matches("*ğ*", "değil"));
    }
}
