//! A quote or a parenthesis comes with its pair. Typed where a term may begin,
//! it is written with its closer and the caret between them; over a selection
//! it goes round it; typed at its own closer, or a quote before an opening
//! one, it steps over it; Backspace in an empty pair takes both, and a
//! phrase's quote never goes alone. Byte offsets throughout.

/// The marks that pair. `<` is not one: it is also `size:<1mb`.
pub const PAIRS: [(char, char); 2] = [('"', '"'), ('(', ')')];

fn boundary(s: &str, mut b: usize) -> usize {
    b = b.min(s.len());
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    b
}

fn one(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

fn closer_of(open: char) -> Option<char> {
    PAIRS.iter().find(|p| p.0 == open).map(|p| p.1)
}

/// Inside a quoted phrase: an odd number of `"` before `at`.
fn in_phrase(query: &str, at: usize) -> bool {
    query[..at].matches('"').count() % 2 == 1
}

/// Parentheses opened before `at` and not yet closed, quotes skipped.
fn open_groups(query: &str, at: usize) -> usize {
    let (mut depth, mut quoted) = (0usize, false);
    for ch in query[..at].chars() {
        match ch {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

/// Where a term may begin, given the character before.
fn term_starts(prev: Option<char>) -> bool {
    prev.is_none_or(|c| c.is_whitespace() || matches!(c, '!' | '|' | ';' | '('))
}

/// Where `open` may be written as an opener: where a term begins, and a
/// quote also where a field's value begins (`path:"`).
fn begins(prev: Option<char>, open: char) -> bool {
    term_starts(prev) || (open == '"' && prev == Some(':'))
}

/// Where a closer may stand: the end, a blank, an operator or a closer.
fn ends(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_whitespace() || matches!(c, ')' | '|' | ';'))
}

/// A key typed with no selection: the pair written, or its closer stepped
/// over. `None`: typed as it is.
pub fn typed(query: &str, caret: usize, key: &str) -> Option<(String, usize)> {
    let ch = one(key)?;
    let c = boundary(query, caret);
    let prev = query[..c].chars().next_back();
    let next = query[c..].chars().next();
    let phrase = in_phrase(query, c);
    let closes = match ch {
        '"' => phrase,
        ')' => !phrase && open_groups(query, c) > 0,
        _ => false,
    };
    if closes && next == Some(ch) {
        return Some((query.to_owned(), c + 1));
    }
    // Before a phrase's opening quote: into it, not a second quote.
    if ch == '"' && !phrase && next == Some('"') {
        return Some((query.to_owned(), c + 1));
    }
    let close = closer_of(ch)?;
    (!phrase && begins(prev, ch) && ends(next))
        .then(|| (format!("{}{ch}{close}{}", &query[..c], &query[c..]), c + 1))
}

/// `"` or `(` typed over a selection: the selection goes inside the pair and
/// stays selected, its direction kept. `(query, anchor, caret)`.
pub fn wrap(query: &str, anchor: usize, caret: usize, key: &str) -> Option<(String, usize, usize)> {
    let ch = one(key)?;
    let close = closer_of(ch)?;
    let (a, c) = (boundary(query, anchor), boundary(query, caret));
    let (lo, hi) = (a.min(c), a.max(c));
    let inner = &query[lo..hi];
    // A quote inside a phrase, or round one, would cut it in two.
    if lo == hi || (ch == '"' && (inner.contains('"') || in_phrase(query, lo))) {
        return None;
    }
    let out = format!("{}{ch}{inner}{close}{}", &query[..lo], &query[hi..]);
    Some(if a <= c {
        (out, lo + 1, hi + 1)
    } else {
        (out, hi + 1, lo + 1)
    })
}

/// Backspace with no selection, right after an opener: an empty pair goes
/// whole, and a phrase where a term begins loses its quotes and keeps its
/// words — so does one the caret stands just past. A parenthesis with
/// something in it stays: it may be a letter of a name (`rapor (1).pdf`).
pub fn backspace(query: &str, caret: usize) -> Option<(String, usize)> {
    let c = boundary(query, caret);
    let open = query[..c].chars().next_back()?;
    let at = c - open.len_utf8();
    let close = closer_of(open)?;
    if in_phrase(query, at) {
        if open != '"' {
            return None;
        }
        let from = query[..at].rfind('"')?;
        if !term_starts(query[..from].chars().next_back()) {
            return None;
        }
        let out = format!("{}{}{}", &query[..from], &query[from + 1..at], &query[c..]);
        return Some((out, at - 1));
    }
    if query[c..].starts_with(close) {
        return Some((format!("{}{}", &query[..at], &query[c + 1..]), at));
    }
    // A field's quoted value keeps its quotes: unquoted, it would split.
    if open != '"' || !term_starts(query[..at].chars().next_back()) {
        return None;
    }
    let end = c + query[c..].find('"')?;
    let out = format!("{}{}{}", &query[..at], &query[c..end], &query[end + 1..]);
    Some((out, at))
}

#[cfg(test)]
mod tests;
