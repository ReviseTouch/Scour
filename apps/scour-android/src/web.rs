//! The rows above the applications: a sum worked out, a timer, a number to
//! dial, a page of the settings, the words to the web or an address to
//! open, and suggestions when they are on. The best is the lowest, nearest
//! the thumb.

use crate::Line;
use crate::answers::{Answer, answers, timer_parts};
use crate::settings::Settings;
use crate::text::Words;
use scour_websearch::{
    Engine, FALLBACK, Offer, SYSTEM, engine, evaluate_with_percent, offer, written,
};

#[derive(Clone)]
pub(crate) enum Does {
    Copy(String),
    Search(String),
    Open(String),
    /// A timer of this many seconds.
    Timer(u32),
    Dial(String),
    /// A page of the settings, by its action.
    Settings(&'static str),
}

impl Does {
    /// The row sends the words off the phone.
    pub(crate) fn outward(&self) -> bool {
        match self {
            Does::Search(_) | Does::Open(_) => true,
            Does::Copy(_) | Does::Timer(_) | Does::Dial(_) | Does::Settings(_) => false,
        }
    }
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
    let sum = evaluate_with_percent(query);
    let said = answers(query);
    // A sum, a timer or a number is not a question for the web, and a
    // number typed is not sent there.
    let asked = sum.is_some() || said.iter().any(|a| !matches!(a, Answer::Settings(_)));
    match offer(query, found).filter(|o| !(asked && matches!(o, Offer::Search(_)))) {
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
    for a in said {
        out.push(answered(a, words));
    }
    if let Some(value) = sum {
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

fn answered(a: Answer, words: &Words) -> Row {
    let (kind, title, detail, does) = match a {
        Answer::Timer(seconds) => {
            let time = timer_parts(seconds)
                .into_iter()
                .map(|(unit, n)| words.with(unit, &[("n", &n.to_string())]))
                .collect::<Vec<_>>()
                .join(" ");
            (
                4,
                words.with("Set a timer: {time}", &[("time", &time)]),
                words.get("In the clock"),
                Does::Timer(seconds),
            )
        }
        Answer::Number(n) => (
            5,
            words.with("Call {number}", &[("number", &n)]),
            String::new(),
            Does::Dial(n),
        ),
        Answer::Settings(page) => (
            6,
            words.get(page.name),
            // The settings' own first page needs no second name.
            if page.name == "Settings" {
                String::new()
            } else {
                words.get("Settings")
            },
            Does::Settings(page.action),
        ),
    };
    Row {
        line: Line {
            kind,
            title: title.into(),
            detail: detail.into(),
        },
        does,
    }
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
