//! The "+" beside the query: the filters a query can take — kind,
//! extension, date, size, place, and words inside files — and under each
//! its choices with how many of the query's files each leaves, counted as
//! the desktop's lens counts them, over the query less that filter. A
//! choice writes the desktop's own term, so the field draws it as a capsule.

use crate::{Phone, SheetRow, field, found, model, put_query, with};
use scour_core::FacetBy;
use scour_proto::{Request, Response};
use scour_ui::lens::{self, Term};
use slint::ComponentHandle;

/// What a row of the sheet does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pick {
    /// A filter's choices.
    Open(Lens),
    /// The query this choice makes.
    Query(String),
    /// The content row, opened for its words.
    Inside,
    /// The address book's accounts, to list people of one or of all.
    People,
    /// The tags given to applications, to list those of one.
    Tags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lens {
    Kind,
    Ext,
    Time,
    Size,
    Place,
}

/// The filters, in the order the sheet lists them: the picture each
/// capsule is drawn with, and its name.
const LENSES: [(Lens, &str, &str); 5] = [
    (Lens::Kind, "shapes", "Kind"),
    (Lens::Ext, "ext", "Extension"),
    (Lens::Time, "clock", "Date"),
    (Lens::Size, "size", "Size"),
    (Lens::Place, "folder", "Location"),
];

/// Extensions a sheet lists, the most common first.
const EXT_TOP: u32 = 10;
/// Folders under the phone's storage a sheet lists, the fullest first.
const DIR_TOP: u32 = 8;

/// The age group that makes a facet's counts exact (the desktop's `exact`).
fn exact() -> FacetBy {
    FacetBy::Age { edges: vec![0] }
}

/// A choice's query, ending in a space so its capsule is settled.
fn settled(q: &str) -> String {
    let q = q.trim_end();
    if q.is_empty() {
        String::new()
    } else {
        format!("{q} ")
    }
}

/// The sheet's first page: the filters, each with what the query holds of
/// it, and reading inside files last.
pub(crate) fn fields(w: &Phone) {
    let Some((title, rows)) = with(|s| {
        let q = &s.query;
        let (name, row) = field::split(q);
        let t = &s.words;
        let terms = lens::terms(&name);
        let mut rows = Vec::new();
        let mut picks = Vec::new();
        for (lens, icon, msgid) in LENSES {
            let held: Vec<String> = terms
                .iter()
                .filter(|term| !term.not && of(lens, &name, term))
                .map(|term| field::look(&name, term.start, term.end, t, &s.volumes).label)
                .collect();
            rows.push(SheetRow {
                icon: icon.into(),
                label: t.get(msgid).into(),
                note: held.join(", ").into(),
                on: !held.is_empty(),
            });
            picks.push(Pick::Open(lens));
        }
        rows.push(SheetRow {
            icon: "read".into(),
            label: t.get("Search inside").into(),
            note: row
                .as_ref()
                .map(field::Row::said)
                .unwrap_or_default()
                .into(),
            on: row.is_some(),
        });
        picks.push(Pick::Inside);
        let zip_on = terms
            .iter()
            .any(|term| !term.not && matches!(term.field, Some("zip" | "inzip")));
        let zip_next = if zip_on {
            settled(&lens::without_field(
                &lens::without_field(q, "zip"),
                "inzip",
            ))
        } else {
            settled(&lens::with_term(q, "zip:"))
        };
        rows.push(SheetRow {
            icon: "archive".into(),
            label: t.get("ZIP contents").into(),
            note: if zip_on { t.get("On") } else { String::new() }.into(),
            on: zip_on,
        });
        picks.push(Pick::Query(zip_next));
        if s.settings.contacts && s.book.allowed {
            let listed = crate::people::listed(q);
            rows.push(SheetRow {
                icon: "person".into(),
                label: t.get("Contacts").into(),
                note: listed
                    .as_ref()
                    .map_or(String::new(), |a| a.clone().unwrap_or_else(|| t.get("All")))
                    .into(),
                on: listed.is_some(),
            });
            picks.push(Pick::People);
        }
        rows.push(SheetRow {
            icon: "apps".into(),
            label: t.get("Applications").into(),
            note: String::new().into(),
            on: matches!(
                scour_ui::apps::ask_from_a_letter(&name),
                scour_ui::apps::Ask::Only(_)
            ),
        });
        picks.push(Pick::Query(crate::apps::listing(&name)));
        if !s.apps.own.tags.is_empty() {
            let asked = crate::own::tags_asked(&name).0;
            rows.push(SheetRow {
                icon: "tag".into(),
                label: t.get("Tags").into(),
                note: asked.join(", ").into(),
                on: !asked.is_empty(),
            });
            picks.push(Pick::Tags);
        }
        s.picks = picks;
        (t.get("Add a filter"), rows)
    }) else {
        return;
    };
    show(w, title, rows, false);
}

/// Whether a term is of the filter `lens`.
fn of(lens: Lens, text: &str, t: &Term) -> bool {
    match lens {
        Lens::Kind => {
            t.field == Some("kind") || scour_ui::frame::short_kind(&text[t.start..t.end]).is_some()
        }
        Lens::Ext => {
            t.field == Some("ext") || scour_ui::frame::short_ext(&text[t.start..t.end]).is_some()
        }
        Lens::Time => t.field == Some("dm"),
        Lens::Size => lens::of_field(text, t, "size"),
        Lens::Place => matches!(t.field, Some("under" | "parent")),
    }
}

fn show(w: &Phone, title: String, rows: Vec<SheetRow>, back: bool) {
    w.set_sheet_title(title.into());
    w.set_sheet_rows(model(rows));
    w.set_sheet_acts(model(Vec::new()));
    w.set_sheet_chips(model(Vec::new()));
    w.set_sheet_back(back);
    w.set_sheet(true);
    // The keyboard down, so the sheet has the screen.
    w.invoke_focus_keys();
}

/// A row tapped: a filter opens on its choices, a choice is written.
pub(crate) fn picked(w: &Phone, at: usize) {
    let Some(Some(pick)) = with(|s| s.picks.get(at).cloned()) else {
        return;
    };
    match pick {
        Pick::Open(lens) => open(w, lens),
        Pick::Query(q) => {
            crate::close_sheet(w);
            put_query(w, q, false);
        }
        Pick::Inside => {
            crate::close_sheet(w);
            if let Some(q) = with(|s| {
                let (name, row) = field::split(&s.query);
                field::join(&name, Some(&row.unwrap_or_default()))
            }) {
                put_query(w, q, false);
            }
            w.invoke_focus_content();
        }
        Pick::People => people(w),
        Pick::Tags => tags(w),
    }
}

/// Every tag given to an application, each with how many have it: a tap
/// lists those alone, as `tag:` does.
fn tags(w: &Phone) {
    let Some((title, rows)) = with(|s| {
        let t = &s.words;
        let asked = crate::own::tags_asked(&s.query).0;
        let own = &s.apps.own;
        let mut rows = Vec::new();
        let mut picks = Vec::new();
        for tag in own.every_tag() {
            let n = own.tags.values().filter(|have| have.contains(&tag)).count();
            rows.push(row(tag.clone(), Some(n as u64), asked.contains(&tag), t));
            picks.push(Pick::Query(format!("tag:{tag} ")));
        }
        s.picks = picks;
        (t.get("Tags"), rows)
    }) else {
        return;
    };
    show(w, title, rows, true);
}

/// The accounts people come from, the most first, each with how many: a
/// tap lists them alone. Counted here, the book being in memory.
fn people(w: &Phone) {
    let Some((title, rows)) = with(|s| {
        let t = &s.words;
        let spelled = t.get("contact:");
        let on = crate::people::listed(&s.query);
        let mut rows = vec![row(
            t.get("All contacts"),
            Some(s.book.people.all.len() as u64),
            on == Some(None),
            t,
        )];
        let mut picks = vec![Pick::Query(crate::people::listing(
            &s.query, &spelled, None,
        ))];
        for (account, n) in s.book.people.every_account() {
            let (label, value) = crate::book::choice(&s.book.people, t, &account);
            let folded = scour_core::text::DefaultFolder::of(&value);
            rows.push(row(
                label,
                Some(n as u64),
                on.as_ref()
                    .is_some_and(|a| a.as_deref() == Some(folded.as_str())),
                t,
            ));
            picks.push(Pick::Query(crate::people::listing(
                &s.query,
                &spelled,
                Some(&value),
            )));
        }
        s.picks = picks;
        (t.get("Contacts"), rows)
    }) else {
        return;
    };
    show(w, title, rows, true);
}

/// One filter's choices, shown once they are counted: a list that grew
/// under the finger would move what it was about to tap.
fn open(w: &Phone, lens: Lens) {
    let Some((q, volumes)) = with(|s| (s.query.clone(), s.volumes.clone())) else {
        return;
    };
    let weak = w.as_weak();
    std::thread::spawn(move || {
        // The catalogue of this thread's own: the window's stays on its.
        let words = crate::text::Words::new(&scour_device::language());
        let choices = choices(lens, &q, &words, &volumes);
        let title = LENSES
            .iter()
            .find(|(l, ..)| *l == lens)
            .map_or(String::new(), |(_, _, msgid)| words.get(msgid));
        let _ = weak.upgrade_in_event_loop(move |w| {
            // The query changed meanwhile: these counts are of another one.
            if with(|s| s.query == q) != Some(true) || !w.get_sheet() {
                return;
            }
            let (rows, picks): (Vec<SheetRow>, Vec<Pick>) = choices.into_iter().unzip();
            with(|s| s.picks = picks);
            show(&w, title, rows, true);
        });
    });
}

/// A choice as its row shows it.
fn row(label: String, n: Option<u64>, on: bool, w: &crate::text::Words) -> SheetRow {
    SheetRow {
        icon: "".into(),
        label: label.into(),
        note: n.map_or(String::new(), |n| w.grouped(n)).into(),
        on,
    }
}

fn facets(query: &str, by: Vec<FacetBy>) -> Option<scour_core::FacetResponse> {
    match found::pool().call(Request::Facets {
        query: query.to_owned(),
        by,
    }) {
        Ok(Response::Facets(f)) => Some(f),
        _ => None,
    }
}

fn count(query: &str) -> Option<u64> {
    match found::pool().call(Request::Count {
        query: query.to_owned(),
        cap: u32::MAX,
    }) {
        Ok(Response::Count { total, .. }) => Some(total),
        _ => None,
    }
}

/// One facet group's pairs.
fn group(f: &scour_core::FacetResponse, which: impl Fn(&FacetBy) -> bool) -> Vec<(String, u64)> {
    f.groups
        .iter()
        .find(|g| which(&g.by))
        .map(|g| g.facets.iter().map(|x| (x.key.clone(), x.count)).collect())
        .unwrap_or_default()
}

/// The choices of `lens` for the query `q`, counted; asked on a thread.
fn choices(
    lens: Lens,
    q: &str,
    w: &crate::text::Words,
    volumes: &[scour_device::Volume],
) -> Vec<(SheetRow, Pick)> {
    // Counted over what is sent, the empty content row left out.
    let base = field::sendable(q);
    match lens {
        Lens::Kind => {
            let f = facets(
                &lens::without_field(&base, "kind"),
                vec![FacetBy::Kind, exact()],
            );
            let counts = f.as_ref().map(|f| group(f, |b| *b == FacetBy::Kind));
            let picked = lens::picked(q, "kind");
            lens::KIND_LABELS
                .iter()
                .filter_map(|&(token, label)| {
                    let n = counts
                        .as_ref()
                        .map(|c| c.iter().find(|(k, _)| k == token).map_or(0, |(_, n)| *n));
                    let on = picked.on.iter().any(|v| v == token);
                    if n == Some(0) && !on {
                        return None;
                    }
                    let (next, _) = lens::value_toggle(q, "kind", token, false);
                    Some((row(w.get(label), n, on, w), Pick::Query(settled(&next))))
                })
                .collect()
        }
        Lens::Ext => {
            let by = FacetBy::Ext { top: EXT_TOP };
            let f = facets(&lens::without_field(&base, "ext"), vec![by, exact()]);
            let mut counts: Vec<(String, Option<u64>)> = f
                .as_ref()
                .map(|f| group(f, |b| matches!(b, FacetBy::Ext { .. })))
                .unwrap_or_default()
                .into_iter()
                .map(|(k, n)| (k, Some(n)))
                .collect();
            if f.is_none() {
                counts = crate::capsules::EXTS
                    .iter()
                    .map(|e| ((*e).to_owned(), None))
                    .collect();
            }
            let picked = lens::picked(q, "ext");
            for v in &picked.on {
                if !counts.iter().any(|(k, _)| k == v) {
                    counts.push((v.clone(), None));
                }
            }
            counts
                .into_iter()
                .map(|(e, n)| {
                    let on = picked.on.contains(&e);
                    let (next, _) = lens::value_toggle(q, "ext", &e, false);
                    (row(format!(".{e}"), n, on, w), Pick::Query(settled(&next)))
                })
                .collect()
        }
        Lens::Time => {
            let edges = lens::PRESET_EDGES.to_vec();
            let f = facets(&lens::time_ask(&base), vec![FacetBy::Age { edges }]);
            let counts = f.as_ref().map(|f| {
                lens::preset_counts(
                    f.groups
                        .first()
                        .map(|g| {
                            g.facets
                                .iter()
                                .map(|x| (x.key.as_str(), x.count))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                )
            });
            let held: Vec<String> = lens::field_terms(q, "dm")
                .iter()
                .filter(|t| !t.not)
                .map(|t| t.value.to_lowercase())
                .collect();
            let rest = lens::without_field(q, "dm");
            lens::TIME_PRESETS
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let on = held.iter().any(|v| v == p.value);
                    let next = if on {
                        rest.clone()
                    } else {
                        lens::with_term(&rest, &format!("dm:{}", p.value))
                    };
                    (
                        row(w.get(p.label), counts.map(|c| c[i]), on, w),
                        Pick::Query(settled(&next)),
                    )
                })
                .collect()
        }
        Lens::Size => {
            let counts: Vec<Option<u64>> =
                lens::size_counts(&base).iter().map(|c| count(c)).collect();
            let held: Vec<usize> = lens::field_terms(q, "size")
                .iter()
                .filter(|t| !t.not)
                .filter_map(|t| lens::size_preset_of(q, t))
                .collect();
            let rest = lens::without_field(q, "size");
            lens::SIZE_PRESETS
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let on = held.contains(&i);
                    let next = if on {
                        rest.clone()
                    } else {
                        lens::with_term(&rest, p.term)
                    };
                    (
                        row(w.get(p.label), counts.get(i).copied().flatten(), on, w),
                        Pick::Query(settled(&next)),
                    )
                })
                .collect()
        }
        Lens::Place => {
            let rest = lens::without_places(q);
            let counted = lens::without_places(&base);
            let held: Vec<String> = lens::terms(q)
                .iter()
                .filter(|t| !t.not && matches!(t.field, Some("under" | "parent")))
                .map(|t| t.value.trim_end_matches('/').to_owned())
                .collect();
            let under = |path: &str| {
                let t = Term {
                    start: 0,
                    end: 0,
                    not: false,
                    field: Some("under"),
                    value: String::new(),
                };
                lens::place(&t, path)
            };
            let mut out = Vec::new();
            let mut place = |label: String, path: &str, n: Option<u64>| {
                let on = held.iter().any(|h| h == path);
                let next = if on {
                    rest.clone()
                } else {
                    lens::with_term(&rest, &under(path))
                };
                out.push((row(label, n, on, w), Pick::Query(settled(&next))));
            };
            for v in volumes {
                let root = v.path.to_string_lossy().into_owned();
                let n = count(&lens::with_term(&counted, &under(&root)));
                place(found::volume_name(v, w), &root, n);
            }
            // The folders of the phone's own storage, the fullest first.
            if let Some(v) = volumes.iter().find(|v| !v.removable) {
                let root = v.path.to_string_lossy().into_owned();
                let by = FacetBy::Dir {
                    path: root.clone(),
                    top: DIR_TOP * 2,
                };
                let children = facets(&counted, vec![by, exact()])
                    .map(|f| group(&f, |b| matches!(b, FacetBy::Dir { .. })))
                    .unwrap_or_default();
                for (name, n) in children
                    .into_iter()
                    .filter(|(name, _)| v.path.join(name).is_dir())
                    .take(DIR_TOP as usize)
                {
                    let path = format!("{root}/{name}");
                    place(found::short(&path, volumes, w), &path, Some(n));
                }
            }
            out
        }
    }
}
