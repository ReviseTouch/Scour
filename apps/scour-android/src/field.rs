//! The query field as the desktop's bar draws it. A filter written whole is a
//! capsule: its picture, its value in words, and a × that takes it out. Plain
//! words stay words. The term being written stays in the field, inside its
//! capsule when it is a filter, so `content:` is the reading picture and the
//! word typed after it.
//!
//! The text is still the one truth. The capsules are how it is drawn, and
//! every change is made to the text and laid out again.

use scour_core::{Role, Span};
use scour_query::{FIELDS, Takes};
use scour_ui::frame;
use scour_ui::lens::{self, Term, TimeSaid};

use crate::text::Words;

/// A capsule's colour, by what the query palette says of its term: the
/// classes the page and the window draw (`cap`, `cap read`, `cap neg`,
/// `cap unread`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// A filter: `ext:pdf`, `kind:image`, `dm:7d`.
    Filter = 0,
    /// Reads inside files: `content:`.
    Reads = 1,
    /// Must not match: `!kind:code`, `!draft`.
    Not = 2,
    /// A field with a value it cannot read yet: `kind:zurna`.
    Unread = 3,
}

/// A term before the field: a capsule, or a plain word as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Piece {
    pub start: usize,
    pub end: usize,
    pub tone: Option<Tone>,
}

/// The query laid out: the pieces, then the field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Laid {
    pub pieces: Vec<Piece>,
    /// The filter being written, from its `!` to its `:`: the field holds
    /// its value.
    pub head: Option<(usize, usize)>,
    /// Where the field's text begins.
    pub at: usize,
}

impl Laid {
    /// What the field holds.
    pub fn draft<'q>(&self, query: &'q str) -> &'q str {
        query.get(self.at..).unwrap_or("")
    }
}

/// The filter a term is: its name before the colon, as the service spells
/// it, for a field this crate's lens does not name (`dc:`, `file:`).
fn field_of(query: &str, t: &Term) -> Option<String> {
    if let Some(f) = t.field {
        return Some(f.to_owned());
    }
    let raw = &query[t.start..t.end];
    let bare = raw.strip_prefix('!').unwrap_or(raw);
    let (name, _) = bare.split_once(':')?;
    let name = name.to_lowercase();
    FIELDS
        .iter()
        .find(|f| f.name == name || f.aliases.contains(&name.as_str()))
        .map(|f| f.name.to_owned())
}

/// A filter that takes no value and is whole as written: `file:`, `doc:`.
fn takes_nothing(field: &str) -> bool {
    FIELDS
        .iter()
        .find(|f| f.name == field)
        .is_some_and(|f| matches!(f.takes, Takes::Nothing))
}

/// `app:` is the phone's own question, the applications, and stays text.
fn kept_text(field: &str) -> bool {
    field == "app"
}

fn inside<'s>(spans: &'s [Span], t: &Term) -> impl Iterator<Item = &'s Span> {
    let (a, b) = (t.start, t.end);
    spans
        .iter()
        .filter(move |s| (s.start as usize) < b && (s.start + s.len) as usize > a)
}

/// Whitespace, or the end of the query, on both sides: a term that is part
/// of an `a|b` group is drawn as it is written.
fn alone(query: &str, t: &Term) -> bool {
    let before = query[..t.start].trim_end();
    let after = query[t.end..].trim_start();
    let left = t.start == 0 || query[..t.start].ends_with(char::is_whitespace);
    let right = t.end == query.len() || query[t.end..].starts_with(char::is_whitespace);
    left && right
        && !before.ends_with('|')
        && !after.starts_with('|')
        && !query[t.start..t.end].contains('|')
}

/// The capsule a settled term is drawn as, or `None` for a plain word.
fn tone(query: &str, t: &Term, spans: &[Span]) -> Option<Tone> {
    if !alone(query, t) {
        return None;
    }
    let raw = &query[t.start..t.end];
    if frame::short_kind(raw).is_some() {
        return Some(if t.not { Tone::Not } else { Tone::Filter });
    }
    let named = inside(spans, t).any(|s| s.role == Role::Field);
    let unread = inside(spans, t).any(|s| s.role.is_warning());
    if let Some(field) = field_of(query, t) {
        if kept_text(&field) || (unread && !named) {
            return None;
        }
        if t.value.trim().is_empty() && !takes_nothing(&field) {
            return None;
        }
        return Some(if unread {
            Tone::Unread
        } else if t.not {
            Tone::Not
        } else if field == "content" {
            Tone::Reads
        } else {
            Tone::Filter
        });
    }
    (t.not && !t.value.trim().is_empty()).then_some(Tone::Not)
}

/// The last term, while it is still being written: nothing after it.
fn open(query: &str, terms: &[Term]) -> Option<usize> {
    let last = terms.last()?;
    (last.end == query.len() && !query.ends_with(char::is_whitespace)).then(|| terms.len() - 1)
}

/// The query laid out: every term up to the last capsule settled before
/// the field, and the field from there on. A filter being written takes the
/// field to itself, and what was typed before it settles.
pub(crate) fn lay(query: &str) -> Laid {
    let spans = scour_query::spans(query);
    let terms = lens::terms(query);
    let open = open(query, &terms);
    let head = open.and_then(|i| {
        let t = &terms[i];
        let field = field_of(query, t)?;
        if kept_text(&field) || !alone(query, t) {
            return None;
        }
        let h = frame::head_of(query, t, |_| true)?;
        Some((i, t.start, h))
    });
    let cut = match head {
        Some((i, ..)) => i,
        None => terms
            .iter()
            .enumerate()
            .filter(|(i, t)| Some(*i) != open && tone(query, t, &spans).is_some())
            .map(|(i, _)| i + 1)
            .next_back()
            .unwrap_or(0),
    };
    let pieces = terms[..cut]
        .iter()
        .map(|t| Piece {
            start: t.start,
            end: t.end,
            tone: tone(query, t, &spans),
        })
        .collect();
    let at = match head {
        Some((_, _, h)) => h,
        None => terms.get(cut).map_or(query.len(), |t| t.start),
    };
    Laid {
        pieces,
        head: head.map(|(_, a, b)| (a, b)),
        at,
    }
}

/// The query as an edit leaves it. `:.` becomes `ext:`, so the extension's
/// capsule opens as it is typed. A shortcut left behind is written out
/// (`v:` is `kind:video`), and a filter left empty goes, as the desktop's
/// does.
pub(crate) fn tidy(query: &str) -> String {
    let terms = lens::terms(query);
    let open = open(query, &terms);
    let mut out = query.to_owned();
    for (i, t) in terms.iter().enumerate().rev() {
        let raw = &query[t.start..t.end];
        let (not, bare) = match raw.strip_prefix('!') {
            Some(b) => ("!", b),
            None => ("", raw),
        };
        if Some(i) == open {
            if let Some(rest) = bare.strip_prefix(":.") {
                out.replace_range(t.start..t.end, &format!("{not}ext:{rest}"));
            }
            continue;
        }
        if let Some(long) = frame::short_kind(raw) {
            out.replace_range(t.start..t.end, &long);
            continue;
        }
        let empty = field_of(query, t).is_some_and(|f| !kept_text(&f) && !takes_nothing(&f))
            && t.value.trim().is_empty()
            && frame::head_of(query, t, |_| true).is_some();
        if empty {
            let end = query[t.end..]
                .find(|c: char| !c.is_whitespace())
                .map_or(query.len(), |k| t.end + k);
            out.replace_range(t.start..end, "");
        }
    }
    out
}

/// The query with the field's text put in: what was before it, and `text`.
pub(crate) fn typed(query: &str, laid: &Laid, text: &str) -> String {
    let before = &query[..laid.at.min(query.len())];
    if laid.head.is_none() && !before.is_empty() && !before.ends_with(char::is_whitespace) {
        return format!("{before} {text}");
    }
    format!("{before}{text}")
}

/// The query without the piece at `at`, and the space after it.
pub(crate) fn without(query: &str, laid: &Laid, at: usize) -> Option<String> {
    let p = laid.pieces.get(at)?;
    let end = query[p.end..]
        .find(|c: char| !c.is_whitespace())
        .map_or(query.len(), |k| p.end + k);
    let mut out = query.to_owned();
    out.replace_range(p.start..end, "");
    Some(out)
}

/// The piece at `at` opened for writing: taken out and put last, where the
/// field is. What the field held settles before it.
pub(crate) fn edit(query: &str, laid: &Laid, at: usize) -> Option<String> {
    let p = laid.pieces.get(at)?;
    let raw = query[p.start..p.end].to_owned();
    let rest = without(query, laid, at)?;
    let rest = rest.trim_end();
    let joined = if rest.is_empty() {
        raw
    } else {
        format!("{rest} {raw}")
    };
    Some(tidy(&joined))
}

/// Backspace with the field empty: the filter being written goes, or else
/// the last piece opens for writing.
pub(crate) fn back(query: &str, laid: &Laid) -> Option<String> {
    if let Some((a, _)) = laid.head {
        let kept = query[..a].trim_end();
        return Some(if kept.is_empty() {
            String::new()
        } else {
            format!("{kept} ")
        });
    }
    let last = laid.pieces.len().checked_sub(1)?;
    edit(query, laid, last)
}

/// The term the content row holds: the first `content:` without `!` that
/// stands alone. Any other is drawn in the name field as a capsule.
fn row_term(query: &str) -> Option<Term> {
    lens::terms(query).into_iter().find(|t| {
        let raw = &query[t.start..t.end];
        // A `|` inside the quotes is one of the words, not a group.
        let grouped = !raw.contains('"') && raw.contains('|');
        t.field == Some("content")
            && !t.not
            && !grouped
            && (t.start == 0 || query[..t.start].ends_with(char::is_whitespace))
            && (t.end == query.len() || query[t.end..].starts_with(char::is_whitespace))
            && !query[..t.start].trim_end().ends_with('|')
            && !query[t.end..].trim_start().starts_with('|')
    })
}

/// The query parted for its two rows: the name field's text, and the
/// content row's words when the query reads inside files. What followed the
/// term closes up behind it, so the field's text is as it was typed.
pub(crate) fn split(query: &str) -> (String, Option<String>) {
    let Some(t) = row_term(query) else {
        return (query.to_owned(), None);
    };
    let end = query[t.end..]
        .find(|c: char| !c.is_whitespace())
        .map_or(query.len(), |k| t.end + k);
    let mut name = query.to_owned();
    name.replace_range(t.start..end, "");
    (name, Some(t.value))
}

/// The row's words as a term writes them: quoted when a space would cut
/// them, and no quote of their own to end the term early.
fn content_term(words: &str) -> String {
    let words = words.replace('"', "");
    if words.contains([' ', '\t', '|', ';']) {
        format!("content:\"{words}\"")
    } else {
        format!("content:{words}")
    }
}

/// The two rows written back as one query: the content term first, so the
/// name field's text, its trailing space with it, is the query's end.
pub(crate) fn join(name: &str, row: Option<&str>) -> String {
    match row {
        None => name.to_owned(),
        Some(words) if name.is_empty() => content_term(words),
        Some(words) => format!("{} {name}", content_term(words)),
    }
}

/// The query as the two rows hold it.
pub(crate) fn normal(query: &str) -> String {
    let (name, row) = split(query);
    join(&name, row.as_deref())
}

/// The name field's text after an edit, put back beside the row's words. A
/// `content:` written in the field goes down to the row, its words after
/// any the row already had; true when one did.
pub(crate) fn merged(name: &str, row: Option<&str>) -> (String, bool) {
    let (name, moved) = split(name);
    let words = match (row, moved.as_deref()) {
        (Some(r), Some(m)) if !r.trim().is_empty() && !m.trim().is_empty() => {
            Some(format!("{} {}", r.trim_end(), m.trim_start()))
        }
        (Some(r), Some(m)) if m.trim().is_empty() => Some(r.to_owned()),
        (_, Some(m)) => Some(m.to_owned()),
        (r, None) => r.map(str::to_owned),
    };
    (join(&name, words.as_deref()), moved.is_some())
}

/// What is sent: the query without the content row while it is empty, as
/// the service would leave the empty term out.
pub(crate) fn sendable(query: &str) -> String {
    match split(query) {
        (name, Some(words)) if words.trim().is_empty() => name,
        _ => query.to_owned(),
    }
}

/// The plain words of the name field go down to the content row, as the
/// "Search inside" capsule did to them: read inside files, not in names.
/// With none, the row opens empty for the words to be typed.
pub(crate) fn words_down(query: &str) -> String {
    let (name, row) = split(query);
    let terms = lens::terms(&name);
    let plain: Vec<&Term> = terms
        .iter()
        .filter(|t| {
            let raw = &name[t.start..t.end];
            t.field.is_none()
                && !t.not
                && field_of(&name, t).is_none()
                && !raw.starts_with(':')
                && alone(&name, t)
        })
        .collect();
    let mut words: Vec<String> = row.into_iter().filter(|r| !r.trim().is_empty()).collect();
    words.extend(plain.iter().map(|t| t.value.clone()));
    let mut rest = name.clone();
    for t in plain.iter().rev() {
        let end = rest[t.end..]
            .find(|c: char| !c.is_whitespace())
            .map_or(rest.len(), |k| t.end + k);
        rest.replace_range(t.start..end, "");
    }
    join(rest.trim_start(), Some(&words.join(" ")))
}

/// The content row's words back up into the name field as words.
pub(crate) fn words_up(query: &str) -> String {
    let (name, row) = split(query);
    let words = row.unwrap_or_default();
    let words = words.trim();
    if words.is_empty() {
        return name;
    }
    let name = name.trim_end();
    if name.is_empty() {
        format!("{words} ")
    } else {
        format!("{name} {words} ")
    }
}

/// What a capsule shows: its picture, the field's name where it has none,
/// and its value in words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Look {
    pub icon: &'static str,
    pub name: String,
    pub label: String,
}

/// The picture a filter's capsule is drawn with: the desktop's
/// (`lens::filter_of`), and the clock for every date.
fn icon(field: &str) -> &'static str {
    match field {
        "dc" | "da" | "dm" => "clock",
        "file" | "folder" | "audio" | "video" | "pic" | "doc" | "exe" | "zip" => "shapes",
        f => lens::filter_of(f).map_or("", |f| f.icon),
    }
}

/// The kind a value names, in the reader's words: `image` is "Görsel".
fn kind_said(name: &str, w: &Words) -> Option<String> {
    scour_core::Kind::from_name(name)
        .and_then(|k| k.first())
        .map(|k| w.get(k.msgid()))
}

/// A date's value in words: "last 7 days", "12–25 November".
fn time_words(value: &str, w: &Words) -> Option<String> {
    let now = crate::now();
    let date = |d: lens::Date| {
        let (y, m, day) = d.ymd();
        let month = w.get(scour_ui::calendar::MONTHS[m as usize - 1]);
        match d.form {
            lens::DateForm::Day => day.to_string(),
            lens::DateForm::DayMonth => format!("{day} {month}"),
            lens::DateForm::DayMonthYear => format!("{day} {month} {y}"),
            lens::DateForm::MonthYear => format!("{month} {y}"),
            lens::DateForm::Year => y.to_string(),
        }
    };
    Some(
        match lens::time_said(value, now, scour_ui::format::local_offset(now))? {
            TimeSaid::Label(m) => w.get(m),
            TimeSaid::Count(m, n) => w.get(m).replace("{n}", &n.to_string()),
            TimeSaid::Date(d) => date(d),
            TimeSaid::Bound(m, d) => w.get(m).replace("{date}", &date(d)),
            TimeSaid::Range(a, b) => format!("{}–{}", date(a), date(b)),
        },
    )
}

/// The capsule of the term `query[start..end]`, as it is drawn.
pub(crate) fn look(
    query: &str,
    start: usize,
    end: usize,
    w: &Words,
    volumes: &[scour_device::Volume],
) -> Look {
    let Some(t) = lens::terms(query)
        .into_iter()
        .find(|t| t.start == start && t.end == end)
    else {
        return Look {
            label: query.get(start..end).unwrap_or("").to_owned(),
            ..Look::default()
        };
    };
    let raw = &query[t.start..t.end];
    // A shortcut is drawn as what it stands for.
    let spelled = frame::short_kind(raw);
    let (text, t) = match &spelled {
        Some(long) => {
            let Some(t) = lens::terms(long).into_iter().next() else {
                return Look::default();
            };
            (long.as_str(), t)
        }
        None => (query, t),
    };
    let Some(field) = field_of(text, &t) else {
        return Look {
            label: t.value.clone(),
            ..Look::default()
        };
    };
    let value = t.value.trim();
    let label = match field.as_str() {
        "ext" => value
            .split([';', '|'])
            .map(|e| e.trim().trim_start_matches('.').to_uppercase())
            .filter(|e| !e.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        "kind" => value
            .split([';', '|'])
            .map(|k| kind_said(k.trim(), w).unwrap_or_else(|| k.trim().to_owned()))
            .collect::<Vec<_>>()
            .join(", "),
        "dm" | "dc" | "da" => time_words(value, w).unwrap_or_else(|| value.to_owned()),
        "size" | "empty" => lens::size_said(text, &t)
            .map(|m| w.get(m))
            .unwrap_or_else(|| value.to_owned()),
        "under" | "parent" => {
            let short = crate::found::short(value.trim_end_matches('/'), volumes, w);
            short
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or(&short)
                .to_owned()
        }
        f if takes_nothing(f) && value.is_empty() => match f {
            "audio" | "video" | "doc" => kind_said(f, w).unwrap_or_else(|| f.to_owned()),
            "pic" => kind_said("image", w).unwrap_or_else(|| f.to_owned()),
            "zip" => kind_said("archive", w).unwrap_or_else(|| f.to_owned()),
            "exe" => kind_said("exec", w).unwrap_or_else(|| f.to_owned()),
            "folder" => kind_said("folder", w).unwrap_or_else(|| f.to_owned()),
            _ => f.to_owned(),
        },
        _ => value.to_owned(),
    };
    let icon = icon(&field);
    Look {
        icon,
        name: if icon.is_empty() {
            field.clone()
        } else {
            String::new()
        },
        label,
    }
}

/// The picture and name of the filter being written, at `query[a..b]`.
pub(crate) fn head_look(query: &str, a: usize, b: usize) -> Look {
    let raw = query.get(a..b).unwrap_or("");
    let bare = raw.strip_prefix('!').unwrap_or(raw);
    let field = bare
        .strip_suffix(':')
        .and_then(|name| field_of(&format!("{name}:x"), &lens::terms(&format!("{name}:x"))[0]))
        .unwrap_or_default();
    let icon = icon(&field);
    Look {
        icon,
        name: if icon.is_empty() {
            field
        } else {
            String::new()
        },
        label: String::new(),
    }
}

/// The tone of the filter being written.
pub(crate) fn head_tone(query: &str, a: usize, b: usize) -> Tone {
    let raw = query.get(a..b).unwrap_or("");
    if raw.starts_with('!') {
        Tone::Not
    } else if head_look(query, a, b).icon == "read" {
        Tone::Reads
    } else {
        Tone::Filter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(q: &str) -> Vec<(&str, Option<Tone>)> {
        lay(q)
            .pieces
            .iter()
            .map(|p| (&q[p.start..p.end], p.tone))
            .collect()
    }

    #[test]
    fn a_filter_written_whole_is_a_capsule_and_words_stay_in_the_field() {
        assert_eq!(caps("ext:pdf rapor"), vec![("ext:pdf", Some(Tone::Filter))]);
        assert_eq!(lay("ext:pdf rapor").draft("ext:pdf rapor"), "rapor");
        // Words before a capsule settle with it, drawn as words.
        assert_eq!(
            caps("rapor ext:pdf "),
            vec![("rapor", None), ("ext:pdf", Some(Tone::Filter))]
        );
        assert_eq!(lay("rapor ext:pdf ").draft("rapor ext:pdf "), "");
        // Plain words alone never leave the field.
        assert!(lay("yıllık rapor ").pieces.is_empty());
        assert_eq!(lay("yıllık rapor ").draft("yıllık rapor "), "yıllık rapor ");
    }

    #[test]
    fn the_filter_being_written_holds_the_field_inside_its_capsule() {
        let q = "rapor content:gen";
        let l = lay(q);
        assert_eq!(l.head.map(|(a, b)| &q[a..b]), Some("content:"));
        assert_eq!(l.draft(q), "gen");
        assert_eq!(caps(q), vec![("rapor", None)]);
        let q = "!kind:";
        assert_eq!(lay(q).head.map(|(a, b)| &q[a..b]), Some("!kind:"));
        assert_eq!(head_tone(q, 0, 6), Tone::Not);
        assert_eq!(head_tone("content:", 0, 8), Tone::Reads);
        // `app:` is the phone's own question.
        assert_eq!(lay("app:").head, None);
    }

    #[test]
    fn colours_come_from_the_query_palettes_classes() {
        assert_eq!(caps("content:fatura x")[0].1, Some(Tone::Reads));
        assert_eq!(caps("!kind:code x")[0].1, Some(Tone::Not));
        assert_eq!(caps("!taslak x")[0].1, Some(Tone::Not));
        assert_eq!(caps("kind:zurna x")[0].1, Some(Tone::Unread));
        // A field the service does not know is a word.
        assert!(caps("zurna:x y").is_empty());
        // Part of an `a|b` group, a filter is drawn as written.
        assert!(caps("ext:pdf|ext:doc x").is_empty());
    }

    #[test]
    fn an_edit_opens_the_extension_writes_out_shortcuts_and_drops_empty_filters() {
        assert_eq!(tidy(":."), "ext:");
        assert_eq!(tidy("!:.pd"), "!ext:pd");
        assert_eq!(tidy(":.pdf "), "ext:pdf ");
        assert_eq!(tidy("v: rapor"), "kind:video rapor");
        assert_eq!(tidy("ext: "), "");
        assert_eq!(tidy("rapor content: x"), "rapor x");
        // The filter being written stays, empty or not.
        assert_eq!(tidy("rapor content:"), "rapor content:");
        assert_eq!(tidy("file: x"), "file: x");
    }

    #[test]
    fn a_capsule_opens_last_and_backspace_takes_the_head_first() {
        let q = "ext:pdf kind:image rapor";
        let l = lay(q);
        assert_eq!(edit(q, &l, 0).as_deref(), Some("kind:image rapor ext:pdf"));
        let opened = "kind:image rapor ext:pdf";
        let l = lay(opened);
        assert_eq!(l.draft(opened), "pdf");
        assert_eq!(caps(opened).len(), 2);
        assert_eq!(without(q, &lay(q), 1).as_deref(), Some("ext:pdf rapor"));
        // The field empty: the head goes, then the last piece opens.
        let q = "kind:image content:";
        assert_eq!(back(q, &lay(q)).as_deref(), Some("kind:image "));
        let q = "kind:image ";
        assert_eq!(back(q, &lay(q)).as_deref(), Some("kind:image"));
        assert_eq!(
            typed("kind:image ", &lay("kind:image "), "x"),
            "kind:image x"
        );
    }

    #[test]
    fn a_capsule_says_its_value_in_words() {
        let w = Words::new("en");
        let l = |q: &str| {
            let t = &lens::terms(q)[0];
            look(q, t.start, t.end, &w, &[])
        };
        assert_eq!(l("ext:pdf;docx").label, "PDF, DOCX");
        assert_eq!(l("ext:pdf").icon, "ext");
        assert_eq!(l(":.pdf").label, "PDF");
        assert_eq!(l("kind:image").label, "Image");
        assert_eq!(l("kind:image").icon, "shapes");
        assert_eq!(l("content:fatura").label, "fatura");
        assert_eq!(l("content:fatura").icon, "read");
        assert_eq!(l("dm:7d").icon, "clock");
        assert_eq!(l("under:/storage/emulated/0/Download").label, "Download");
        assert_eq!(l("dc:2026").icon, "clock");
        let named = l("path:rapor");
        assert_eq!((named.icon, named.name.as_str()), ("", "path"));
    }

    #[test]
    fn the_content_row_holds_the_first_content_term_written_first() {
        assert_eq!(
            split("content:fatura rapor"),
            ("rapor".into(), Some("fatura".into()))
        );
        // The field's trailing space is kept: it settles what was typed.
        assert_eq!(
            split("content:\"yıllık gelir\" rapor "),
            ("rapor ".into(), Some("yıllık gelir".into()))
        );
        assert_eq!(split("a content:x b"), ("a b".into(), Some("x".into())));
        assert_eq!(split("!content:x a"), ("!content:x a".into(), None));
        assert_eq!(normal("rapor content:x"), "content:x rapor ");
        assert_eq!(join("rapor", Some("a b")), "content:\"a b\" rapor");
        assert_eq!(join("", Some("")), "content:");
        assert_eq!(join("", Some("a\"b")), "content:ab");
        // An empty row is not sent: the service would leave it out.
        assert_eq!(sendable("content: rapor"), "rapor");
        assert_eq!(sendable("content:x rapor"), "content:x rapor");
        assert_eq!(split("content: rapor"), ("rapor".into(), Some("".into())));
        // The row's words come back as typed, a space at their end too.
        for words in ["a ", "yıllık gelir ", "a;b", "x|y"] {
            assert_eq!(split(&join("rapor", Some(words))).1.as_deref(), Some(words));
        }
    }

    #[test]
    fn content_typed_in_the_name_field_goes_down_to_the_row() {
        assert_eq!(
            merged("rapor content:", None),
            ("content: rapor ".into(), true)
        );
        assert_eq!(
            merged("rapor content:gen", Some("yıl")),
            ("content:\"yıl gen\" rapor ".into(), true)
        );
        assert_eq!(
            merged("rapor", Some("x")),
            ("content:x rapor".into(), false)
        );
        assert_eq!(
            words_down("ext:pdf yıllık rapor"),
            "content:\"yıllık rapor\" ext:pdf "
        );
        assert_eq!(words_down("ext:pdf "), "content: ext:pdf ");
        assert_eq!(words_up("content:\"a b\" ext:pdf"), "ext:pdf a b ");
        assert_eq!(words_up("content: x"), "x");
    }
}
