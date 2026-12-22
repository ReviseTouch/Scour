//! A capsule's frame — `!`, the field name, `:`, and enclosing quotes — is part
//! of the capsule rather than editable text. Only the value after `:` is typed
//! into; moving, selecting, or deleting treats the frame as one indivisible unit.

use crate::lens::{self, Term};

fn clamp_boundary(s: &str, mut b: usize) -> usize {
    b = b.min(s.len());
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    b
}

/// Byte offset right after `:` when `t` is a recognised filter capsule.
pub fn head_of(query: &str, t: &Term, mut known_field: impl FnMut(&Term) -> bool) -> Option<usize> {
    let raw = query.get(t.start..t.end)?;
    let bare = raw.strip_prefix('!').unwrap_or(raw);
    if bare.starts_with('"') {
        return None;
    }
    let colon = bare.find(':')?;
    let name = &bare[..colon];
    if name.chars().count() < 2 || !name.chars().all(char::is_alphabetic) {
        return None;
    }
    if !(t.field.is_some() || known_field(t)) {
        return None;
    }
    Some(t.start + usize::from(t.not) + colon + 1)
}

/// Where editable value characters begin inside a capsule (past an opening `"`).
pub fn value_start(query: &str, head: usize, end: usize) -> usize {
    if head < end && query.as_bytes().get(head) == Some(&b'"') {
        head + 1
    } else {
        head
    }
}

/// Keep the caret and any selection out of a capsule's locked `field:` header.
pub fn clamp_selection(
    query: &str,
    prev_cursor: usize,
    anchor: usize,
    cursor: usize,
    mut known_field: impl FnMut(&Term) -> bool,
) -> (usize, usize) {
    let (a, c) = (clamp_boundary(query, anchor), clamp_boundary(query, cursor));
    let prev = clamp_boundary(query, prev_cursor);
    if a == c {
        for t in lens::terms(query) {
            let Some(head) = head_of(query, &t, &mut known_field) else {
                continue;
            };
            let entry = value_start(query, head, t.end);
            if c > t.start && c < entry {
                let snapped = if prev >= entry && c < prev {
                    t.start
                } else {
                    entry
                };
                return (snapped, snapped);
            }
        }
        return (a, c);
    }
    let (mut lo, mut hi) = (a.min(c), a.max(c));
    for t in lens::terms(query) {
        let Some(head) = head_of(query, &t, &mut known_field) else {
            continue;
        };
        if lo < head && hi > t.start {
            lo = lo.min(t.start);
            hi = hi.max(t.end);
        }
    }
    if a <= c { (lo, hi) } else { (hi, lo) }
}

/// Snap a pointer press onto the capsule's value rather than its `field:` badge.
pub fn snap_press(query: &str, offset: usize, mut known_field: impl FnMut(&Term) -> bool) -> usize {
    let off = clamp_boundary(query, offset);
    for t in lens::terms(query) {
        let Some(head) = head_of(query, &t, &mut known_field) else {
            continue;
        };
        let entry = value_start(query, head, t.end);
        if off >= t.start && off < entry {
            return entry;
        }
    }
    off
}

/// Double-click range: on the `field:` badge selects the whole capsule; on the
/// value selects only the value so typing immediately replaces `docx` in `ext:docx`.
pub fn word_range(
    query: &str,
    at: usize,
    mut known_field: impl FnMut(&Term) -> bool,
) -> (usize, usize) {
    let at = clamp_boundary(query, at);
    for t in lens::terms(query) {
        if at < t.start || at > t.end {
            continue;
        }
        if let Some(head) = head_of(query, &t, &mut known_field) {
            if at < head {
                return (t.start, t.end);
            }
            let s = value_start(query, head, t.end);
            let e = if t.end > s && query.as_bytes().get(t.end - 1) == Some(&b'"') {
                t.end - 1
            } else {
                t.end
            };
            return (s, e);
        }
        return (t.start, t.end);
    }
    (at, at)
}

/// Backspace at a capsule's frame: never breaks `field:`, removes the whole
/// capsule when its value is empty, and avoids merging the preceding word into `field:`.
pub fn backspace(
    query: &str,
    cursor: usize,
    mut known_field: impl FnMut(&Term) -> bool,
) -> Option<(String, usize)> {
    let c = clamp_boundary(query, cursor);
    let b = query.as_bytes();
    for t in lens::terms(query) {
        let Some(head) = head_of(query, &t, &mut known_field) else {
            continue;
        };
        let quoted = b.get(head) == Some(&b'"');
        if quoted && c == t.end && c > head + 1 && b[c - 1] == b'"' {
            return Some((query.to_string(), c - 1));
        }
        if quoted && c == head + 1 && b.get(c) == Some(&b'"') {
            return Some((format!("{}{}", &query[..head], &query[head + 2..]), head));
        }
        if c == head && c == t.end {
            return Some(lens::replace(query, &t, ""));
        }
        let entry = value_start(query, head, t.end);
        if c > t.start && c <= entry {
            return Some((query.to_string(), entry));
        }
        if c == t.start && c >= 2 && b[c - 1] == b' ' && !b[c - 2].is_ascii_whitespace() {
            return Some((query.to_string(), c - 1));
        }
    }
    None
}

/// Ctrl+Backspace in a capsule, by stages: the word of its value before the
/// caret, the frame kept; with nothing left in it, the capsule. Slint's word
/// runs from space to space, so `ext:docx` went whole, frame and all.
pub fn backspace_word(
    query: &str,
    cursor: usize,
    mut known_field: impl FnMut(&Term) -> bool,
) -> Option<(String, usize)> {
    let c = clamp_boundary(query, cursor);
    let b = query.as_bytes();
    for t in lens::terms(query) {
        if c <= t.start || c > t.end {
            continue;
        }
        let Some(head) = head_of(query, &t, &mut known_field) else {
            continue;
        };
        let entry = value_start(query, head, t.end);
        // A closing quote is the frame's: the caret past it is at the value's end.
        let close = if entry > head && t.end > entry && b[t.end - 1] == b'"' {
            t.end - 1
        } else {
            t.end
        };
        let at = c.min(close);
        if at <= entry {
            return Some(if close <= entry {
                lens::replace(query, &t, "")
            } else {
                (query.to_string(), entry)
            });
        }
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let kept = query[entry..at]
            .trim_end_matches(|ch: char| !word(ch))
            .trim_end_matches(word);
        let mut j = entry + kept.len();
        // The last of a list goes with the `;` before it: `ext:pdf;docx`, then `ext:pdf`.
        if at == close {
            let rest = query[entry..j].trim_end_matches([';', ' ']);
            if query[entry + rest.len()..j].contains(';') {
                j = entry + rest.len();
            }
        }
        return Some((format!("{}{}", &query[..j], &query[at..]), j));
    }
    None
}

/// Delete at a capsule's leading edge removes the whole capsule instead of its first letter.
pub fn delete_forward(
    query: &str,
    cursor: usize,
    mut known_field: impl FnMut(&Term) -> bool,
) -> Option<(String, usize)> {
    let c = clamp_boundary(query, cursor);
    let b = query.as_bytes();
    for t in lens::terms(query) {
        let Some(head) = head_of(query, &t, &mut known_field) else {
            continue;
        };
        if c == t.start {
            return Some(lens::replace(query, &t, ""));
        }
        if c > t.start && c < head {
            return Some((query.to_string(), value_start(query, head, t.end)));
        }
        if c + 1 == t.start && b.get(c) == Some(&b' ') && c > 0 && !b[c - 1].is_ascii_whitespace() {
            return Some((query.to_string(), t.start));
        }
    }
    None
}

/// Typing right before a capsule (`|ext:docx`) keeps a separating space so the
/// capsule's `field:` badge is never merged with new text.
pub fn insert_before(
    query: &str,
    cursor: usize,
    inserted: &str,
    mut known_field: impl FnMut(&Term) -> bool,
) -> Option<(String, usize)> {
    // A key that is not a letter — an arrow, End, F2 — arrives as text too, in
    // the private use area: written in, it was a blank before the capsule.
    let key = |ch: char| ch.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&ch);
    if inserted.is_empty() || inserted.chars().any(key) {
        return None;
    }
    if inserted.ends_with(char::is_whitespace) {
        return None;
    }
    let c = clamp_boundary(query, cursor);
    for t in lens::terms(query) {
        if c == t.start && head_of(query, &t, &mut known_field).is_some() {
            let out = format!("{}{inserted} {}", &query[..c], &query[c..]);
            return Some((out, c + inserted.len()));
        }
    }
    None
}

/// Tab: the empty place at the end of the query, where a new term starts,
/// wherever the caret was. A space follows the last term, so the caret
/// stands outside a capsule rather than in its value.
pub fn empty_end(query: &str) -> (String, usize) {
    if query.is_empty() || query.ends_with(char::is_whitespace) {
        return (query.to_owned(), query.len());
    }
    (format!("{query} "), query.len() + 1)
}

/// The types in two keystrokes, as the service reads them
/// (`scour_query::SHORT_KINDS`; the window's tests keep the two alike).
pub const SHORT_KINDS: &[(char, &str)] = &[
    ('v', "video"),
    ('i', "image"),
    ('d', "doc"),
    ('z', "archive"),
    ('s', "audio"),
    ('e', "exec"),
];

/// The applications in two keystrokes, `a:` for `app:`: the service's
/// `scour_query::SHORT_APP`.
pub const SHORT_APP: char = 'a';

/// `:.pdf` as `ext:pdf`, several kept apart by `;`: the service's
/// `scour_query::short_ext`, which the window's tests hold this to.
pub fn short_ext(bare: &str) -> Option<String> {
    let rest = bare.strip_prefix(":.")?;
    let ok = |e: &str| {
        !e.is_empty()
            && e.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
    };
    let exts: Vec<&str> = rest.split(';').map(|e| e.trim_start_matches('.')).collect();
    exts.iter().all(|e| ok(e)).then(|| exts.join(";"))
}

/// `v:` as the capsule it stands for, `kind:video`, `a:` as `app:` — and
/// `a:krita` as `app:krita`, the words kept — and `:.pdf` as `ext:pdf`, the
/// `!` kept; `None` for any other term.
pub fn short_kind(raw: &str) -> Option<String> {
    let (not, bare) = match raw.strip_prefix('!') {
        Some(b) => ("!", b),
        None => ("", raw),
    };
    if let Some(exts) = short_ext(bare) {
        return Some(format!("{not}ext:{exts}"));
    }
    if let Some(words) = app_words(bare) {
        return Some(format!("{not}app:{words}"));
    }
    let mut chars = bare.chars();
    let (letter, colon, rest) = (chars.next()?, chars.next()?, chars.next());
    if colon != ':' || rest.is_some() {
        return None;
    }
    let letter = match letter {
        'İ' | 'I' | 'ı' => 'i',
        c => c.to_lowercase().next()?,
    };
    if letter == SHORT_APP {
        return Some(format!("{not}app:"));
    }
    SHORT_KINDS
        .iter()
        .find(|(c, _)| *c == letter)
        .map(|(_, kind)| format!("{not}kind:{kind}"))
}

/// The words after `a:` (`!` already off), when there are some: `a:krita`
/// is `app:krita`. Not a slash: `a:\x` and `a:/x` are a drive's paths.
fn app_words(bare: &str) -> Option<&str> {
    let mut chars = bare.char_indices();
    let (_, letter) = chars.next()?;
    let (at, colon) = chars.next()?;
    if colon != ':' || !letter.to_lowercase().eq([SHORT_APP]) {
        return None;
    }
    let rest = &bare[at + 1..];
    (!rest.is_empty() && !rest.starts_with(['\\', '/'])).then_some(rest)
}

/// A letter typed right after `a:`: the capsule it stands for, `app:`, with
/// the letter in it and the caret after it — the words narrow it from the
/// first. A space, a slash or a backslash is not one: `a: ` is
/// [`spell_at`]'s, `a:\` a drive's path.
pub fn spell_app_at(query: &str, caret: usize, typed: &str) -> Option<(String, usize)> {
    let c = clamp_boundary(query, caret);
    let first = typed.chars().next()?;
    if first.is_whitespace() || matches!(first, '\\' | '/' | '"' | '(') {
        return None;
    }
    let t = lens::terms(query).into_iter().find(|t| t.end == c)?;
    if short_kind(&query[t.start..t.end])?.trim_start_matches('!') != "app:" {
        return None;
    }
    let not = if query[t.start..].starts_with('!') {
        "!"
    } else {
        ""
    };
    let out = format!("{}{not}app:{typed}{}", &query[..t.start], &query[c..]);
    Some((out, t.start + not.len() + "app:".len() + typed.len()))
}

/// A space typed right after `v:`: the shortcut written out, the space after
/// it, and the caret past the space, where the next term starts.
pub fn spell_at(query: &str, caret: usize) -> Option<(String, usize)> {
    let c = clamp_boundary(query, caret);
    let t = lens::terms(query).into_iter().find(|t| t.end == c)?;
    let long = short_kind(&query[t.start..t.end])?;
    let out = format!("{}{long} {}", &query[..t.start], &query[c..]);
    Some((out, t.start + long.len() + 1))
}

/// Every shortcut in `query` written out: what Tab does before it goes to
/// the end, and what a query put in whole is shown as.
pub fn spell_out(query: &str) -> String {
    let mut out = query.to_owned();
    for t in lens::terms(query).into_iter().rev() {
        if let Some(long) = short_kind(&query[t.start..t.end]) {
            out.replace_range(t.start..t.end, &long);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(t: &Term) -> bool {
        t.field.is_some()
    }

    /// `a:krita` is `app:krita`: written out whole, on a space, and from the
    /// first letter typed after the colon. A drive's path is left alone.
    #[test]
    fn the_words_after_a_are_the_applications_words() {
        assert_eq!(short_kind("a:chrome").as_deref(), Some("app:chrome"));
        assert_eq!(short_kind("!A:chrome").as_deref(), Some("!app:chrome"));
        assert_eq!(short_kind("a:\\x"), None);
        assert_eq!(short_kind("a:/x"), None);
        assert_eq!(short_kind("v:x"), None, "a type takes no words");
        assert_eq!(spell_out("rapor a:chrome"), "rapor app:chrome");
        assert_eq!(
            spell_out("aç a€ ağaç"),
            "aç a€ ağaç",
            "a letter after a, not a colon"
        );
        assert_eq!(spell_at("a:chrome", 8), Some(("app:chrome ".into(), 11)));
        assert_eq!(spell_app_at("a:", 2, "c"), Some(("app:c".into(), 5)));
        assert_eq!(
            spell_app_at("x !A: y", 5, "k"),
            Some(("x !app:k y".into(), 8))
        );
        assert_eq!(spell_app_at("a:", 2, "/"), None);
        assert_eq!(spell_app_at("a:", 2, " "), None);
        assert_eq!(spell_app_at("v:", 2, "c"), None);
        assert_eq!(
            spell_app_at("a:c", 3, "h"),
            None,
            "once only: then it is a capsule"
        );
    }

    /// One Ctrl+Backspace at a time, from `ext:pdf;docx` to nothing: the
    /// words first, the capsule only once it is empty.
    #[test]
    fn ctrl_backspace_takes_a_word_and_the_capsule_only_once_it_is_empty() {
        let mut q = "rapor ext:pdf;docx".to_string();
        let mut c = q.len();
        let mut seen = Vec::new();
        while let Some((next, at)) = backspace_word(&q, c, known) {
            seen.push(format!("{next}|{at}"));
            (q, c) = (next, at);
        }
        assert_eq!(seen, ["rapor ext:pdf|13", "rapor ext:|10", "rapor|5"]);
        // In the middle of a list the `;` stays: only the end of one leaves it hanging.
        assert_eq!(
            backspace_word("ext:pdf;docx", 7, known),
            Some(("ext:;docx".into(), 4))
        );
        // Inside quotes the quotes stay until nothing is between them.
        assert_eq!(
            backspace_word(r#"under:"a b""#, 11, known),
            Some((r#"under:"a ""#.into(), 9))
        );
        assert_eq!(
            backspace_word(r#"under:"""#, 8, known),
            Some((String::new(), 0))
        );
        // In the middle of the value, only what is before the caret.
        assert_eq!(
            backspace_word("dm:7d rapor", 4, known),
            Some(("dm:d rapor".into(), 3))
        );
        // A capsule whole with nothing in it goes at once; a plain word is not ours.
        assert_eq!(
            backspace_word("app: krita", 4, known),
            Some(("krita".into(), 0))
        );
        assert_eq!(backspace_word("rapor", 5, known), None);
        assert_eq!(backspace_word("ext:pdf rapor", 13, known), None);
    }

    /// `v:` and a space is the type capsule and room for the next term;
    /// anything longer, or a letter that names no type, is left as typed.
    #[test]
    fn a_letter_and_a_colon_is_written_out_when_it_is_left() {
        assert_eq!(spell_at("v:", 2), Some(("kind:video ".into(), 11)));
        assert_eq!(
            spell_at("rapor !d:", 9),
            Some(("rapor !kind:doc ".into(), 16))
        );
        assert_eq!(
            spell_at("İ: rapor", "İ:".len()),
            Some(("kind:image  rapor".into(), 11))
        );
        assert_eq!(spell_at("rapor v:", 5), None);
        assert_eq!(spell_at(":.PDF", 5), Some(("ext:PDF ".into(), 8)));
        assert_eq!(
            spell_at("rapor !:.pdf;docx", 17),
            Some(("rapor !ext:pdf;docx ".into(), 20))
        );
        assert_eq!(spell_out(":.pdf rapor"), "ext:pdf rapor");
        for q in [":.", ":.pdf;", ".pdf", ":.a:b"] {
            assert_eq!(spell_at(q, q.len()), None, "{q}");
        }
        for q in ["d:\\x", "v:x", "q:", "vv:", "v"] {
            assert_eq!(spell_at(q, q.len()), None, "{q}");
        }
        assert_eq!(
            spell_out("v: rapor Z: !s: A:"),
            "kind:video rapor kind:archive !kind:audio app:"
        );
        assert_eq!(spell_at("a:", 2), Some(("app: ".into(), 5)));
        assert_eq!(spell_out("d:\\proje"), "d:\\proje");
    }

    /// From the front, from inside a capsule or from the middle of a word,
    /// Tab lands past the last term, in a space of its own.
    #[test]
    fn tab_goes_to_the_empty_place_at_the_end() {
        assert_eq!(empty_end(""), (String::new(), 0));
        assert_eq!(empty_end("ext:odt"), ("ext:odt ".to_owned(), 8));
        assert_eq!(empty_end("ext:odt "), ("ext:odt ".to_owned(), 8));
        assert_eq!(
            empty_end("rapor ext:odt dm:today"),
            ("rapor ext:odt dm:today ".to_owned(), 23)
        );
        assert_eq!(empty_end("ğüş"), ("ğüş ".to_owned(), 7));
    }

    /// An arrow or End pressed in front of a capsule moves the caret; it is
    /// not text to keep apart from the capsule.
    #[test]
    fn a_key_that_is_not_a_letter_is_not_written_before_a_capsule() {
        let q = "ext:docx";
        assert!(insert_before(q, 0, "a", known).is_some());
        for key in ["\u{F72B}", "\u{F703}", "\u{1b}"] {
            assert_eq!(insert_before(q, 0, key, known), None, "{key:?}");
        }
    }

    #[test]
    fn caret_never_stands_inside_capsule_header() {
        let q = "ext:docx";
        assert_eq!(clamp_selection(q, 0, 2, 2, known), (4, 4));
        assert_eq!(clamp_selection(q, 4, 3, 3, known), (0, 0));
        assert_eq!(clamp_selection(q, 0, 1, 1, known), (4, 4));
        assert_eq!(snap_press(q, 0, known), 4);
        assert_eq!(snap_press(q, 2, known), 4);
        assert_eq!(snap_press(q, 6, known), 6);
    }

    #[test]
    fn backspace_and_delete_protect_capsule_header() {
        assert_eq!(
            backspace("ext:docx", 4, known),
            Some(("ext:docx".into(), 4))
        );
        assert_eq!(backspace("ext:", 4, known), Some((String::new(), 0)));
        assert_eq!(
            backspace("rapor ext:docx", 6, known),
            Some(("rapor ext:docx".into(), 5))
        );
        assert_eq!(
            delete_forward("rapor ext:docx", 6, known),
            Some(("rapor".into(), 5))
        );
        assert_eq!(
            insert_before("ext:docx", 0, "a", known),
            Some(("a ext:docx".into(), 1))
        );
    }

    #[test]
    fn selection_and_double_click_respect_capsule_boundary() {
        let q = "ext:docx";
        assert_eq!(clamp_selection(q, 8, 6, 2, known), (8, 0));
        assert_eq!(clamp_selection(q, 4, 4, 7, known), (4, 7));
        assert_eq!(word_range(q, 6, known), (4, 8));
        assert_eq!(word_range(q, 1, known), (0, 8));
    }
}
