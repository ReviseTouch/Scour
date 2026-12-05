//! The rows above the applications: a sum worked out, the words to the web
//! or an address to open, and suggestions when they are on. The best is the
//! lowest, nearest the thumb.

use crate::Line;
use crate::settings::Settings;
use crate::text::Words;
use scour_websearch::{Engine, FALLBACK, Offer, SYSTEM, engine, evaluate, offer, written};

pub(crate) enum Does {
    Copy(String),
    Search(String),
    Open(String),
}

pub(crate) struct Row {
    pub line: Line,
    pub does: Does,
}

/// The rows for `query` when `found` things matched it; `suggested` are the
/// engine's words for this very query.
pub(crate) fn rows(
    query: &str,
    found: usize,
    settings: &Settings,
    suggested: &[String],
    words: &Words,
) -> Vec<Row> {
    let mut out = Vec::new();
    for s in suggested.iter().rev() {
        out.push(Row {
            line: Line {
                kind: 3,
                title: s.as_str().into(),
                detail: "".into(),
            },
            does: Does::Search(s.clone()),
        });
    }
    match offer(query, found) {
        Some(Offer::Search(w)) => out.push(Row {
            line: Line {
                kind: 1,
                title: words
                    .with("Search the web for “{words}”", &[("words", &w)])
                    .into(),
                detail: words
                    .with(
                        "With {engine}",
                        &[("engine", &engine_name(settings, words))],
                    )
                    .into(),
            },
            does: Does::Search(w),
        }),
        Some(Offer::Open(url)) => out.push(Row {
            line: Line {
                kind: 2,
                title: words.with("Open {address}", &[("address", &url)]).into(),
                detail: "".into(),
            },
            does: Does::Open(url),
        }),
        None => {}
    }
    if let Some(value) = evaluate(query) {
        let shown = written(value, words.comma());
        out.push(Row {
            line: Line {
                kind: 0,
                title: format!("= {shown}").into(),
                detail: words.get("Tap to copy").into(),
            },
            does: Does::Copy(shown),
        });
    }
    out
}

/// The engine searched with; `None` for the phone's own search.
pub(crate) fn chosen(settings: &Settings) -> Option<&'static Engine> {
    if settings.engine == SYSTEM {
        None
    } else {
        engine(&settings.engine).or_else(|| engine(FALLBACK))
    }
}

/// Where suggestions come from: the chosen engine, or the fallback for the
/// phone's own search, whose engine is not known here.
pub(crate) fn suggester(settings: &Settings) -> &'static Engine {
    chosen(settings)
        .or_else(|| engine(FALLBACK))
        .unwrap_or(&scour_websearch::ENGINES[0])
}

pub(crate) fn engine_name(settings: &Settings, words: &Words) -> String {
    match chosen(settings) {
        Some(e) => e.name.to_owned(),
        None => words.get("The phone's search"),
    }
}
