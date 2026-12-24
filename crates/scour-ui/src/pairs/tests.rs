use super::*;

/// `‸` marks the caret and `⟨` the selection's other end.
fn read(marked: &str) -> (String, usize, usize) {
    let (mut text, mut anchor, mut caret) = (String::new(), None, 0);
    for ch in marked.chars() {
        match ch {
            '‸' => caret = text.len(),
            '⟨' => anchor = Some(text.len()),
            _ => text.push(ch),
        }
    }
    (text, anchor.unwrap_or(caret), caret)
}

fn mark(text: &str, anchor: usize, caret: usize) -> String {
    let mut out = text.to_owned();
    let (hi, lo) = (anchor.max(caret), anchor.min(caret));
    let tag = |at: usize| if at == caret { '‸' } else { '⟨' };
    out.insert(hi, tag(hi));
    if lo != hi {
        out.insert(lo, tag(lo));
    }
    out
}

fn ty(marked: &str, key: &str) -> Option<String> {
    let (q, _, c) = read(marked);
    typed(&q, c, key).map(|(q, c)| mark(&q, c, c))
}

fn wr(marked: &str, key: &str) -> Option<String> {
    let (q, a, c) = read(marked);
    wrap(&q, a, c, key).map(|(q, a, c)| mark(&q, a, c))
}

fn back(marked: &str) -> Option<String> {
    let (q, _, c) = read(marked);
    backspace(&q, c).map(|(q, c)| mark(&q, c, c))
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

#[test]
fn the_markers_read_back_as_written() {
    for s in ["‸", "ab‸", "⟨ab‸", "‸ab⟨", "ğü ⟨ş‸ x"] {
        let (q, a, c) = read(s);
        assert_eq!(mark(&q, a, c), s);
    }
}

/// Where a term may begin, a quote or `(` is written with its closer.
#[test]
fn an_opener_comes_with_its_closer_where_a_term_begins() {
    assert_eq!(ty("‸", "\""), some("\"‸\""));
    assert_eq!(ty("rapor ‸", "\""), some("rapor \"‸\""));
    assert_eq!(ty("path:‸", "\""), some("path:\"‸\""));
    assert_eq!(ty("‸", "("), some("(‸)"));
    assert_eq!(ty("!‸", "("), some("!(‸)"));
    assert_eq!(ty("a|‸", "("), some("a|(‸)"));
    assert_eq!(ty("(‸)", "\""), some("(\"‸\")"));
    assert_eq!(ty("ğüş ‸ x", "("), some("ğüş (‸) x"));
}

/// In a word, before one, or inside a phrase it is a letter.
#[test]
fn elsewhere_an_opener_is_typed_as_it_is() {
    assert_eq!(ty("rapor‸", "\""), None);
    assert_eq!(ty("rapor‸", "("), None);
    assert_eq!(ty("ext:‸", "("), None);
    assert_eq!(ty("‸rapor", "("), None);
    assert_eq!(ty("\"a ‸\"", "("), None);
    assert_eq!(ty("\"ab‸", "\""), None);
    assert_eq!(ty("‸", "<"), None);
    assert_eq!(ty("‸", "x"), None);
    assert_eq!(ty("‸", "(("), None);
}

/// Typed at its own closer, the closer is stepped over, not doubled.
#[test]
fn a_closer_typed_at_its_closer_steps_over() {
    assert_eq!(ty("\"ab‸\"", "\""), some("\"ab\"‸"));
    assert_eq!(ty("\"‸\"", "\""), some("\"\"‸"));
    assert_eq!(ty("(a|b‸)", ")"), some("(a|b)‸"));
    assert_eq!(ty("rapor (1‸).pdf", ")"), some("rapor (1)‸.pdf"));
    assert_eq!(ty("‸\"ab\"", "\""), some("\"‸ab\""));
    assert_eq!(ty("x ‸\"\"", "\""), some("x \"‸\""));
    assert_eq!(ty("a‸)", ")"), None);
    assert_eq!(ty("\"(‸)\"", ")"), None);
}

/// Over a selection the pair goes round it, which stays selected.
#[test]
fn an_opener_over_a_selection_goes_round_it() {
    assert_eq!(wr("⟨rapor‸", "\""), some("\"⟨rapor‸\""));
    assert_eq!(wr("x ‸rapor 2⟨ y", "("), some("x (‸rapor 2⟨) y"));
    assert_eq!(wr("⟨ğüş‸", "("), some("(⟨ğüş‸)"));
    assert_eq!(wr("\"a ⟨b‸\"", "("), some("\"a (⟨b‸)\""));
    assert_eq!(wr("⟨a \"b\"‸", "\""), None);
    assert_eq!(wr("\"a ⟨b‸\"", "\""), None);
    assert_eq!(wr("ab‸", "\""), None);
    assert_eq!(wr("⟨ab‸", ")"), None);
}

/// Backspace in an empty pair takes both halves; just inside a phrase its
/// quotes go and its words stay.
#[test]
fn backspace_takes_an_empty_pair_and_a_phrases_quotes() {
    assert_eq!(back("\"‸\""), some("‸"));
    assert_eq!(back("rapor \"‸\" x"), some("rapor ‸ x"));
    assert_eq!(back("(‸)"), some("‸"));
    assert_eq!(back("path:\"‸\""), some("path:‸"));
    assert_eq!(back("\"‸ab c\" x"), some("‸ab c x"));
    assert_eq!(back("!\"‸ğü\""), some("!‸ğü"));
    // Just past its closing quote: the same, a quote never goes alone.
    assert_eq!(back("\"ab\"‸"), some("ab‸"));
    assert_eq!(back("x \"a b\"‸ y"), some("x a b‸ y"));
    assert_eq!(back("\"\"‸"), some("‸"));
}

/// Anywhere else Backspace takes one character, as it always did.
#[test]
fn elsewhere_backspace_is_left_alone() {
    assert_eq!(back("path:\"‸My Docs\""), None);
    assert_eq!(back("rapor (‸1).pdf"), None);
    assert_eq!(back("path:\"My Docs\"‸"), None);
    assert_eq!(back("\"a (‸)\""), None);
    assert_eq!(back("\"‸ab"), None);
    assert_eq!(back("ab‸"), None);
    assert_eq!(back("‸"), None);
}
