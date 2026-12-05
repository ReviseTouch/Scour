//! The row under the query, the desktop's kind rail for a thumb: one tap
//! writes the desktop's own term into the query — `kind:doc`, `ext:pdf;docx`,
//! `content:` — so the service reads it as it reads any face's, and what a
//! tap did can be seen and deleted in the text.

use scour_ui::lens::{self, Term};
use scour_ui::query;

/// The kinds offered, in the order shown: what a phone holds most. Labels
/// are the desktop rail's (`lens::kind_label`).
pub(crate) const KINDS: &[&str] = &["doc", "image", "video", "audio", "archive", "folder"];

/// The extensions the extension sheet offers, four to a row: a phone's
/// documents, pictures, sound and video, and what packs them.
pub(crate) const EXTS: &[&str] = &[
    "pdf", "docx", "xlsx", "pptx", "txt", "jpg", "png", "heic", "mp4", "mp3", "m4a", "zip", "apk",
    "epub", "csv", "odt",
];

/// The term written with nothing after it, so the person types the word.
const CONTENT: &str = "content:";

/// What a capsule's tap does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Tap {
    /// The query as it is to be, with nothing more to type.
    Query(String),
    /// The query, and the caret after it for the word to come.
    Type(String),
    /// The extension sheet.
    Exts,
}

/// The capsules in order: reading inside files, the kinds, the extensions.
pub(crate) const CAPSULES: usize = 1 + KINDS.len() + 1;

/// What the capsule at `at` does to `text`.
pub(crate) fn tap(text: &str, at: usize) -> Tap {
    match at {
        0 => read_or_not(text),
        n if n <= KINDS.len() => {
            Tap::Query(spaced(&query::toggle(text, &query::of_kind(KINDS[n - 1]))))
        }
        _ => Tap::Exts,
    }
}

/// Whether the capsule at `at` is in force in `text`.
pub(crate) fn on(text: &str, at: usize) -> bool {
    match at {
        0 => reads(text),
        n if n <= KINDS.len() => query::has_term(text, &query::of_kind(KINDS[n - 1])),
        _ => !exts(text).is_empty(),
    }
}

/// Whether the query reads inside files: a `content:` term, written out or
/// not yet.
pub(crate) fn reads(text: &str) -> bool {
    lens::terms(text).iter().any(|t| t.field == Some("content"))
}

/// Whether the query is only `content:` waiting for its word: the service
/// leaves an empty term out and would list every file.
pub(crate) fn waiting(text: &str) -> bool {
    let terms = lens::terms(text);
    !terms.is_empty()
        && terms
            .iter()
            .all(|t| t.field == Some("content") && t.value.trim().is_empty())
}

/// Inside files and back: every plain word becomes a `content:` term, every
/// `content:` term the word again. With no word to read for, `content:` is
/// written for the word to be typed after it.
fn read_or_not(text: &str) -> Tap {
    let terms = lens::terms(text);
    let reading = terms.iter().any(|t| t.field == Some("content"));
    let mut cuts: Vec<(&Term, String)> = Vec::new();
    for t in &terms {
        if reading && t.field == Some("content") {
            let word = if t.value.trim().is_empty() {
                String::new()
            } else {
                format!("{}{}", if t.not { "!" } else { "" }, quoted(&t.value))
            };
            cuts.push((t, word));
        } else if !reading && plain(&text[t.start..t.end]) && !t.value.trim().is_empty() {
            cuts.push((t, format!("{CONTENT}{}", quoted(&t.value))));
        }
    }
    if !reading && cuts.is_empty() {
        let kept = text.trim_end();
        return Tap::Type(if kept.is_empty() {
            CONTENT.to_owned()
        } else {
            format!("{kept} {CONTENT}")
        });
    }
    Tap::Query(spaced(&splice(text, &cuts)))
}

/// The extensions the query asks for: every `ext:` list and `:.pdf` it
/// holds, in the order written, without dots and in lower case.
pub(crate) fn exts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in lens::terms(text) {
        for e in ext_values(text, &t) {
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    out
}

/// The extension `ext` taken out of the query's list, or put in: all the
/// lists the query holds become one `ext:` term where the first stood, and
/// none when the last extension goes.
pub(crate) fn flip_ext(text: &str, ext: &str) -> String {
    let mut list = exts(text);
    match list.iter().position(|e| e == ext) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(ext.to_owned()),
    }
    let terms = lens::terms(text);
    let lists: Vec<&Term> = terms
        .iter()
        .filter(|t| !ext_values(text, t).is_empty())
        .collect();
    let term = (!list.is_empty()).then(|| format!("ext:{}", list.join(";")));
    let Some((first, rest)) = lists.split_first() else {
        let kept = text.trim_end();
        return spaced(&match term {
            Some(t) if kept.is_empty() => t,
            Some(t) => format!("{kept} {t}"),
            None => kept.to_owned(),
        });
    };
    let mut cuts = vec![(*first, term.unwrap_or_default())];
    cuts.extend(rest.iter().map(|t| (*t, String::new())));
    spaced(&splice(text, &cuts))
}

/// The query without any extension.
pub(crate) fn no_exts(text: &str) -> String {
    let terms = lens::terms(text);
    let cuts: Vec<(&Term, String)> = terms
        .iter()
        .filter(|t| !ext_values(text, t).is_empty())
        .map(|t| (t, String::new()))
        .collect();
    spaced(&splice(text, &cuts))
}

/// The extensions one term asks for: `ext:pdf;docx` and `:.pdf`, not `!ext:`.
fn ext_values(text: &str, t: &Term) -> Vec<String> {
    let raw = &text[t.start..t.end];
    let list = if t.not {
        None
    } else if t.field == Some("ext") {
        Some(t.value.clone())
    } else {
        scour_ui::frame::short_ext(raw)
    };
    list.map(|l| {
        l.split(';')
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

/// A word with no field and no `!`: what is looked for in names.
fn plain(raw: &str) -> bool {
    if raw.starts_with('!') || raw.starts_with(':') {
        return false;
    }
    if raw.starts_with('"') {
        return true;
    }
    !raw.split_once(':')
        .is_some_and(|(f, _)| !f.is_empty() && f.chars().all(char::is_alphabetic))
}

/// A value as a term writes it: quoted when a space would cut it in two.
fn quoted(v: &str) -> String {
    if v.contains([' ', '|', ';']) {
        format!("\"{v}\"")
    } else {
        v.to_owned()
    }
}

/// `text` with each term's bytes replaced, front to back.
fn splice(text: &str, cuts: &[(&Term, String)]) -> String {
    let mut sorted: Vec<&(&Term, String)> = cuts.iter().collect();
    sorted.sort_by_key(|(t, _)| t.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (t, with) in sorted {
        out.push_str(&text[at..t.start]);
        out.push_str(with);
        at = t.end;
    }
    out.push_str(&text[at..]);
    out
}

/// One space between terms and one after the last, so the next word typed
/// is a term of its own; nothing when nothing is left.
fn spaced(text: &str) -> String {
    let words = query::terms(text);
    if words.is_empty() {
        String::new()
    } else {
        format!("{} ", words.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_written_replaced_and_taken_out() {
        assert_eq!(tap("kira", 1), Tap::Query("kira kind:doc ".into()));
        assert_eq!(
            tap("kira kind:doc", 2),
            Tap::Query("kira kind:image ".into())
        );
        assert_eq!(tap("kira kind:doc ", 1), Tap::Query("kira ".into()));
        assert!(on("kira kind:doc", 1));
        assert!(!on("kira kind:doc", 2));
    }

    #[test]
    fn inside_files_turns_the_words_and_back() {
        assert_eq!(
            tap("kira 2024", 0),
            Tap::Query("content:kira content:2024 ".into())
        );
        assert_eq!(
            tap("content:kira content:2024 ", 0),
            Tap::Query("kira 2024 ".into())
        );
        // A filter and an excluded word stay as they are.
        assert_eq!(
            tap("kira kind:doc !eski", 0),
            Tap::Query("content:kira kind:doc !eski ".into())
        );
        assert_eq!(
            tap("\"aylık rapor\"", 0),
            Tap::Query("content:\"aylık rapor\" ".into())
        );
        assert!(on("content:kira", 0));
    }

    #[test]
    fn inside_files_with_no_word_waits_for_one() {
        assert_eq!(tap("", 0), Tap::Type("content:".into()));
        assert_eq!(tap("kind:doc ", 0), Tap::Type("kind:doc content:".into()));
        // Written and nothing typed: pressed again, it goes.
        assert!(on("kind:doc content:", 0));
        assert_eq!(tap("kind:doc content:", 0), Tap::Query("kind:doc ".into()));
        assert!(waiting("content:"));
        assert!(!waiting("kind:doc content:"));
        assert!(!waiting("content:kira"));
    }

    #[test]
    fn extensions_make_one_list() {
        assert_eq!(flip_ext("kira", "pdf"), "kira ext:pdf ");
        assert_eq!(flip_ext("kira ext:pdf", "docx"), "kira ext:pdf;docx ");
        assert_eq!(flip_ext("ext:pdf;docx kira", "pdf"), "ext:docx kira ");
        assert_eq!(flip_ext("ext:pdf kira", "pdf"), "kira ");
        // The short form joins the list it is part of.
        assert_eq!(flip_ext(":.pdf kira", "docx"), "ext:pdf;docx kira ");
        assert_eq!(exts("Ext:PDF;.docx"), ["pdf", "docx"]);
        // An excluded extension is not one asked for.
        assert!(exts("!ext:log").is_empty());
        assert_eq!(no_exts("ext:pdf kira :.txt"), "kira ");
        assert!(on("kira ext:pdf", CAPSULES - 1));
    }
}
