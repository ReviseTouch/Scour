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
    /// A plain word while the content row is open: the name side of a word
    /// read for in both, drawn plain and taken out by its ×.
    Word = 4,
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

/// The capsule a settled term is drawn as, or `None` for a plain word. With
/// `words`, the content row open, a plain word is a capsule too.
fn tone(query: &str, t: &Term, spans: &[Span], words: bool) -> Option<Tone> {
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
    if t.value.trim().is_empty() || raw.starts_with(':') {
        return None;
    }
    if t.not {
        Some(Tone::Not)
    } else {
        words.then_some(Tone::Word)
    }
}

/// The last term, while it is still being written: nothing after it.
fn open(query: &str, terms: &[Term]) -> Option<usize> {
    let last = terms.last()?;
    (last.end == query.len() && !query.ends_with(char::is_whitespace)).then(|| terms.len() - 1)
}

/// The query laid out: every term up to the last capsule settled before
/// the field, and the field from there on. A filter being written takes the
/// field to itself, and what was typed before it settles. With `words`, the
/// content row open, every settled word is a capsule.
pub(crate) fn lay(query: &str, words: bool) -> Laid {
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
            .filter(|(i, t)| Some(*i) != open && tone(query, t, &spans, words).is_some())
            .map(|(i, _)| i + 1)
            .next_back()
            .unwrap_or(0),
    };
    let pieces = terms[..cut]
        .iter()
        .map(|t| Piece {
            start: t.start,
            end: t.end,
            tone: tone(query, t, &spans, words),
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

/// The terms the content row holds: every `content:` without `!` that
/// stands alone. Any other is drawn in the name field as a capsule.
fn row_terms(query: &str) -> Vec<Term> {
    lens::terms(query)
        .into_iter()
        .filter(|t| {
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
        .collect()
}

/// The content row: the words read for, each a capsule of its own, and the
/// word being typed. Written as one `content:` term to a word, the one being
/// typed last and written even empty: `content:kira content:2024 content:`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Row {
    pub words: Vec<String>,
    pub draft: String,
}

impl Row {
    /// Every word it reads for, the one being typed last.
    pub fn said(&self) -> String {
        let mut all = self.words.clone();
        let draft = self.draft.trim();
        if !draft.is_empty() {
            all.push(draft.to_owned());
        }
        all.join(" ")
    }

    /// A word put last, unless it is there already.
    fn add(&mut self, word: &str) {
        let word = word.trim();
        if !word.is_empty() && !self.words.iter().any(|w| w == word) {
            self.words.push(word.to_owned());
        }
    }

    /// The word being typed settled as a capsule.
    fn settled(mut self) -> Row {
        let draft = std::mem::take(&mut self.draft);
        self.add(&draft);
        self
    }
}

/// The query parted for its two rows: the name field's text, and the
/// content row when the query reads inside files. What followed each term
/// closes up behind it, so the field's text is as it was typed.
pub(crate) fn split(query: &str) -> (String, Option<Row>) {
    let terms = row_terms(query);
    let Some((last, before)) = terms.split_last() else {
        return (query.to_owned(), None);
    };
    let mut name = query.to_owned();
    for t in terms.iter().rev() {
        let end = query[t.end..]
            .find(|c: char| !c.is_whitespace())
            .map_or(query.len(), |k| t.end + k);
        name.replace_range(t.start..end, "");
    }
    let words = before
        .iter()
        .map(|t| t.value.clone())
        .filter(|v| !v.trim().is_empty())
        .collect();
    let row = Row {
        words,
        draft: last.value.clone(),
    };
    (name, Some(row))
}

/// A word as a term writes it: quoted when a space would cut it, and no
/// quote of its own to end the term early.
fn content_term(words: &str) -> String {
    let words = words.replace('"', "");
    if words.contains([' ', '\t', '|', ';']) {
        format!("content:\"{words}\"")
    } else {
        format!("content:{words}")
    }
}

/// The row's terms, the word being typed last; `all` writes it empty too.
fn row_written(row: &Row, all: bool) -> Vec<String> {
    let mut terms: Vec<String> = row.words.iter().map(|w| content_term(w)).collect();
    if all || !row.draft.trim().is_empty() {
        terms.push(content_term(&row.draft));
    }
    terms
}

/// The two rows written back as one query: the content terms first, so the
/// name field's text, its trailing space with it, is the query's end.
pub(crate) fn join(name: &str, row: Option<&Row>) -> String {
    let Some(row) = row else {
        return name.to_owned();
    };
    let terms = row_written(row, true).join(" ");
    if name.is_empty() {
        terms
    } else {
        format!("{terms} {name}")
    }
}

/// The query as the two rows hold it.
pub(crate) fn normal(query: &str) -> String {
    let (name, row) = split(query);
    join(&name, row.as_ref())
}

/// The name field's text after an edit, put back beside the row. A
/// `content:` written in the field goes down to the row, the word being
/// typed there settling before it; true when one did.
pub(crate) fn merged(name: &str, row: Option<&Row>) -> (String, bool) {
    let (name, moved) = split(name);
    let row = match (row, &moved) {
        (Some(r), Some(m)) => {
            let mut r = r.clone().settled();
            for w in &m.words {
                r.add(w);
            }
            r.draft.clone_from(&m.draft);
            Some(r)
        }
        (None, Some(m)) => Some(m.clone()),
        (r, None) => r.cloned(),
    };
    (join(&name, row.as_ref()), moved.is_some())
}

/// What is sent: the query without the word being typed in the row while it
/// is empty, as the service would leave the empty term out.
pub(crate) fn sendable(query: &str) -> String {
    match split(query) {
        (name, Some(row)) => {
            let terms = row_written(&row, false);
            if terms.is_empty() {
                name
            } else if name.is_empty() {
                terms.join(" ")
            } else {
                format!("{} {name}", terms.join(" "))
            }
        }
        (name, None) => name,
    }
}

/// A query as it is remembered and offered again: a quoted value without
/// the spaces at its ends — `content:"müteferrika "` was typed with one —
/// a term left empty by that gone, and the whole trimmed.
pub(crate) fn remembered(query: &str) -> String {
    let mut out = query.to_owned();
    for t in lens::terms(query).iter().rev() {
        let raw = &query[t.start..t.end];
        let (Some(a), Some(b)) = (raw.find('"'), raw.rfind('"')) else {
            continue;
        };
        if a == b || raw[a + 1..b].trim() == &raw[a + 1..b] {
            continue;
        }
        let inner = raw[a + 1..b].trim();
        if inner.is_empty() {
            // The term goes, and the space after it.
            let end = if out[t.end..].starts_with(' ') {
                t.end + 1
            } else {
                t.end
            };
            out.replace_range(t.start..end, "");
        } else {
            let kept = format!("{}\"{inner}\"{}", &raw[..a], &raw[b + 1..]);
            out.replace_range(t.start..t.end, &kept);
        }
    }
    out.trim().to_owned()
}

/// The plain words of the name field: no filter, no `!`, alone.
fn plain_words(name: &str) -> Vec<String> {
    lens::terms(name)
        .iter()
        .filter(|t| {
            let raw = &name[t.start..t.end];
            t.field.is_none()
                && !t.not
                && field_of(name, t).is_none()
                && !raw.starts_with(':')
                && alone(name, t)
                && !t.value.trim().is_empty()
        })
        .map(|t| t.value.clone())
        .collect()
}

/// The "Search inside" capsule: the plain words of the name field copied to
/// the content row, each a capsule there, and staying where they are; the
/// files have them in their names and inside them. With none, the row opens
/// empty for the words to be typed.
pub(crate) fn words_down(query: &str) -> String {
    let (name, row) = split(query);
    let mut row = row.unwrap_or_default().settled();
    for w in plain_words(&name) {
        row.add(&w);
    }
    let name = name.trim();
    let name = if name.is_empty() {
        String::new()
    } else {
        format!("{name} ")
    };
    join(&name, Some(&row))
}

/// The content row closed: its words go, the name field's stay.
pub(crate) fn inside_off(query: &str) -> String {
    split(query).0
}

/// The row as its input's text leaves it: a word followed by a space is
/// settled as a capsule, what follows the last space is still being typed.
pub(crate) fn row_typed(row: Row, text: &str) -> Row {
    let mut row = Row {
        draft: String::new(),
        ..row
    };
    let mut parts: Vec<&str> = text.split(char::is_whitespace).collect();
    let last = parts.pop().unwrap_or("");
    for p in parts {
        row.add(p);
    }
    row.draft = last.to_owned();
    row
}

/// The row's word at `at` opened for writing: taken out and put where the
/// word being typed is, which settles first.
pub(crate) fn row_edit(row: Row, at: usize) -> Option<Row> {
    let mut row = row;
    if at >= row.words.len() {
        return None;
    }
    let word = row.words.remove(at);
    let mut row = row.settled();
    row.words.retain(|w| *w != word);
    row.draft = word;
    Some(row)
}

/// The row without its word at `at`.
pub(crate) fn row_without(row: Row, at: usize) -> Option<Row> {
    let mut row = row;
    (at < row.words.len()).then(|| {
        row.words.remove(at);
        row
    })
}

/// Backspace with nothing being typed in the row: its last word opens for
/// writing.
pub(crate) fn row_back(row: Row) -> Option<Row> {
    if !row.draft.is_empty() || row.words.is_empty() {
        return None;
    }
    let last = row.words.len() - 1;
    row_edit(row, last)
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
        "file" | "folder" | "audio" | "video" | "pic" | "doc" | "exe" | "archive" | "pkg" => {
            "shapes"
        }
        "zip" | "inzip" | "withzip" => "archive",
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
            "archive" => kind_said("archive", w).unwrap_or_else(|| f.to_owned()),
            "pkg" => kind_said("package", w).unwrap_or_else(|| f.to_owned()),
            "zip" | "inzip" | "withzip" => w.get("ZIP contents"),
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
        lay(q, false)
            .pieces
            .iter()
            .map(|p| (&q[p.start..p.end], p.tone))
            .collect()
    }

    #[test]
    fn a_filter_written_whole_is_a_capsule_and_words_stay_in_the_field() {
        assert_eq!(caps("ext:pdf rapor"), vec![("ext:pdf", Some(Tone::Filter))]);
        assert_eq!(lay("ext:pdf rapor", false).draft("ext:pdf rapor"), "rapor");
        // Words before a capsule settle with it, drawn as words.
        assert_eq!(
            caps("rapor ext:pdf "),
            vec![("rapor", None), ("ext:pdf", Some(Tone::Filter))]
        );
        assert_eq!(lay("rapor ext:pdf ", false).draft("rapor ext:pdf "), "");
        // Plain words alone never leave the field.
        assert!(lay("yıllık rapor ", false).pieces.is_empty());
        assert_eq!(
            lay("yıllık rapor ", false).draft("yıllık rapor "),
            "yıllık rapor "
        );
    }

    #[test]
    fn the_filter_being_written_holds_the_field_inside_its_capsule() {
        let q = "rapor content:gen";
        let l = lay(q, false);
        assert_eq!(l.head.map(|(a, b)| &q[a..b]), Some("content:"));
        assert_eq!(l.draft(q), "gen");
        assert_eq!(caps(q), vec![("rapor", None)]);
        let q = "!kind:";
        assert_eq!(lay(q, false).head.map(|(a, b)| &q[a..b]), Some("!kind:"));
        assert_eq!(head_tone(q, 0, 6), Tone::Not);
        assert_eq!(head_tone("content:", 0, 8), Tone::Reads);
        // `app:` is the phone's own question.
        assert_eq!(lay("app:", false).head, None);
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
        let l = lay(q, false);
        assert_eq!(edit(q, &l, 0).as_deref(), Some("kind:image rapor ext:pdf"));
        let opened = "kind:image rapor ext:pdf";
        let l = lay(opened, false);
        assert_eq!(l.draft(opened), "pdf");
        assert_eq!(caps(opened).len(), 2);
        assert_eq!(
            without(q, &lay(q, false), 1).as_deref(),
            Some("ext:pdf rapor")
        );
        // The field empty: the head goes, then the last piece opens.
        let q = "kind:image content:";
        assert_eq!(back(q, &lay(q, false)).as_deref(), Some("kind:image "));
        let q = "kind:image ";
        assert_eq!(back(q, &lay(q, false)).as_deref(), Some("kind:image"));
        assert_eq!(
            typed("kind:image ", &lay("kind:image ", false), "x"),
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
    fn the_content_row_holds_every_content_term_the_last_being_typed() {
        let row = |words: &[&str], draft: &str| Row {
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            draft: draft.to_owned(),
        };
        assert_eq!(
            split("content:fatura rapor"),
            ("rapor".into(), Some(row(&[], "fatura")))
        );
        assert_eq!(
            split("content:kira content:2024 content: kira 2024 "),
            ("kira 2024 ".into(), Some(row(&["kira", "2024"], "")))
        );
        // A quoted word is one capsule.
        assert_eq!(
            split("content:\"yıllık gelir\" content: rapor "),
            ("rapor ".into(), Some(row(&["yıllık gelir"], "")))
        );
        assert_eq!(split("a content:x b"), ("a b".into(), Some(row(&[], "x"))));
        assert_eq!(split("!content:x a"), ("!content:x a".into(), None));
        assert_eq!(normal("rapor content:x"), "content:x rapor ");
        assert_eq!(
            join("rapor", Some(&row(&["a b", "c"], ""))),
            "content:\"a b\" content:c content: rapor"
        );
        assert_eq!(join("", Some(&Row::default())), "content:");
        assert_eq!(join("", Some(&row(&[], "a\"b"))), "content:ab");
        // The word being typed is not sent while it is empty.
        assert_eq!(sendable("content: rapor"), "rapor");
        assert_eq!(sendable("content:x rapor"), "content:x rapor");
        assert_eq!(
            sendable("content:kira content: kira "),
            "content:kira kira "
        );
        assert_eq!(
            split("content: rapor"),
            ("rapor".into(), Some(row(&[], "")))
        );
        for r in [
            row(&["a"], ""),
            row(&["yıllık gelir", "x"], "y"),
            row(&[], "a;b"),
        ] {
            assert_eq!(split(&join("rapor", Some(&r))).1, Some(r));
        }
    }

    #[test]
    fn content_typed_in_the_name_field_goes_down_to_the_row() {
        let row = |words: &[&str], draft: &str| Row {
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            draft: draft.to_owned(),
        };
        assert_eq!(
            merged("rapor content:", None),
            ("content: rapor ".into(), true)
        );
        // What the row was typing settles; the moved word is typed on.
        assert_eq!(
            merged("rapor content:gen", Some(&row(&[], "yıl"))),
            ("content:yıl content:gen rapor ".into(), true)
        );
        assert_eq!(
            merged("rapor", Some(&row(&[], "x"))),
            ("content:x rapor".into(), false)
        );
    }

    #[test]
    fn inside_files_copies_the_words_and_closing_leaves_them() {
        // Copied, not moved: the words stay in the name field.
        assert_eq!(
            words_down("kira 2024"),
            "content:kira content:2024 content: kira 2024 "
        );
        // A filter and an excluded word stay where they are and are not copied.
        assert_eq!(
            words_down("ext:pdf yıllık rapor !eski"),
            "content:yıllık content:rapor content: ext:pdf yıllık rapor !eski "
        );
        assert_eq!(
            words_down("\"aylık rapor\""),
            "content:\"aylık rapor\" content: \"aylık rapor\" "
        );
        // With no word, the row opens empty.
        assert_eq!(words_down("ext:pdf "), "content: ext:pdf ");
        assert_eq!(words_down(""), "content:");
        // Closed again: the row's words go, the name field's stay.
        assert_eq!(
            inside_off("content:kira content:2024 content: kira 2024 "),
            "kira 2024 "
        );
        assert_eq!(inside_off("content:x content: "), "");
    }

    #[test]
    fn with_the_row_open_each_word_is_a_capsule_on_both_sides() {
        let q = "kira 2024 ";
        let open = lay(q, true);
        assert_eq!(
            open.pieces
                .iter()
                .map(|p| (&q[p.start..p.end], p.tone))
                .collect::<Vec<_>>(),
            vec![("kira", Some(Tone::Word)), ("2024", Some(Tone::Word))]
        );
        assert_eq!(open.draft(q), "");
        // Its × takes the word out of the name field alone.
        assert_eq!(without(q, &open, 0).as_deref(), Some("2024 "));
        // A word still being typed is in the field; filters keep their tone.
        let q = "ext:pdf !eski kira 20";
        let l = lay(q, true);
        assert_eq!(
            l.pieces.iter().map(|p| p.tone).collect::<Vec<_>>(),
            vec![Some(Tone::Filter), Some(Tone::Not), Some(Tone::Word)]
        );
        assert_eq!(l.draft(q), "20");
        // Closed, plain words are plain again.
        assert!(lay("kira 2024 ", false).pieces.is_empty());
    }

    #[test]
    fn a_query_is_remembered_without_spaces_at_a_quotes_ends() {
        assert_eq!(
            remembered("content:\"müteferrika \" kind:doc osmanli"),
            "content:\"müteferrika\" kind:doc osmanli"
        );
        assert_eq!(remembered("content:\" \" kira "), "kira");
        assert_eq!(remembered("\"a  b\" c"), "\"a  b\" c");
        let (_, row) = split(&remembered("content:\"müteferrika \" osmanli"));
        assert_eq!(row.unwrap().said(), "müteferrika");
    }

    #[test]
    fn the_row_settles_a_word_at_a_space_and_takes_each_out_alone() {
        let row = |words: &[&str], draft: &str| Row {
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            draft: draft.to_owned(),
        };
        assert_eq!(row_typed(row(&["kira"], ""), "fat"), row(&["kira"], "fat"));
        assert_eq!(
            row_typed(row(&["kira"], "fat"), "fatura "),
            row(&["kira", "fatura"], "")
        );
        assert_eq!(row_typed(row(&[], ""), "a b c"), row(&["a", "b"], "c"));
        // A word already there is not doubled.
        assert_eq!(row_typed(row(&["kira"], ""), "kira "), row(&["kira"], ""));
        assert_eq!(
            row_without(row(&["kira", "2024"], ""), 0),
            Some(row(&["2024"], ""))
        );
        assert_eq!(row_without(row(&["kira"], ""), 3), None);
        // Tapped, a word opens for writing; what was being typed settles.
        assert_eq!(
            row_edit(row(&["kira", "2024"], "fa"), 0),
            Some(row(&["2024", "fa"], "kira"))
        );
        assert_eq!(
            row_back(row(&["kira", "2024"], "")),
            Some(row(&["kira"], "2024"))
        );
        assert_eq!(row_back(row(&["kira"], "x")), None);
        assert_eq!(row(&["a"], "b ").said(), "a b");
    }
}
