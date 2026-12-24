//! The rows above the applications: a sum worked out, a timer, a number to
//! dial, a page of the settings, the words to the web or an address to
//! open, and suggestions when they are on. The best is the lowest, nearest
//! the thumb.

use crate::Line;
use crate::answers::{Answer, answers, timer_said};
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
    /// The phone app's list of calls, from the missed calls' count.
    Calls,
    /// The messaging app, from the unread messages' count.
    Texts,
}

impl Does {
    /// The row sends the words off the phone.
    pub(crate) fn outward(&self) -> bool {
        match self {
            Does::Search(_) | Does::Open(_) => true,
            Does::Copy(_)
            | Does::Timer(_)
            | Does::Dial(_)
            | Does::Settings(_)
            | Does::Calls
            | Does::Texts => false,
        }
    }
}

pub(crate) struct Row {
    pub line: Line,
    pub does: Does,
}

impl Row {
    /// The query's answer — a sum, a timer, a number, an address, a
    /// settings page — drawn by the thumb, below the people; a search or a
    /// suggestion stays with the files.
    pub(crate) fn answers(&self) -> bool {
        !matches!(self.does, Does::Search(_))
    }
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
    let said = answers(query);
    // A number written with dashes is dialled, not taken away.
    let sum = evaluate_with_percent(query)
        .filter(|_| !said.iter().any(|a| matches!(a, Answer::Number(_))));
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
                title: shown.as_str().into(),
                detail: format!("{} · {}", query.trim(), words.get("Tap to copy")).into(),
            },
            does: Does::Copy(shown),
        });
    }
    out
}

fn answered(a: Answer, words: &Words) -> Row {
    let (kind, title, detail, does) = match a {
        Answer::Timer(seconds) => {
            let (id, [h, m, s]) = timer_said(seconds);
            (
                4,
                words.with(
                    id,
                    &[
                        ("h", &h.to_string()),
                        ("m", &m.to_string()),
                        ("s", &s.to_string()),
                    ],
                ),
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

/// The setting's value for the person's own engine.
pub(crate) const CUSTOM: &str = "custom";

/// The person's own engine, when it is the one chosen: its address, `%s`
/// where the words go.
pub(crate) fn own_engine(settings: &Settings) -> Option<&str> {
    (settings.engine == CUSTOM && usable(&settings.engine_url))
        .then_some(settings.engine_url.as_str())
}

/// An address a search can be sent to: the web's, with a place for the
/// words.
pub(crate) fn usable(url: &str) -> bool {
    let lower = url.trim().to_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && url.contains("%s")
}

/// An address as it is kept: trimmed, its scheme in lower case — a
/// keyboard writes `Https://`, and Android matches a scheme letter for
/// letter, so no browser would answer it.
pub(crate) fn tidied(url: &str) -> String {
    let url = url.trim();
    match url.find("://") {
        Some(at) => format!("{}{}", url[..at].to_ascii_lowercase(), &url[at..]),
        None => url.to_owned(),
    }
}

/// The address the words go to on the person's own engine.
pub(crate) fn own_search(url: &str, words: &str) -> String {
    url.trim()
        .replace("%s", &scour_websearch::encode(words.trim()))
}

/// The host an address names: what the person's own engine is called.
pub(crate) fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .to_owned()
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
    if let Some(url) = own_engine(settings) {
        return host(url);
    }
    match chosen(settings) {
        Some(e) => e.name.to_owned(),
        None => words.get("The phone's search"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_own_engine_takes_the_words_where_it_says() {
        assert!(usable("https://ara.example/search?q=%s"));
        assert!(!usable("https://ara.example/search?q="));
        assert!(!usable("ara.example/?q=%s"));
        assert_eq!(
            own_search("https://ara.example/?q=%s&l=tr", "kira 2024"),
            "https://ara.example/?q=kira+2024&l=tr"
        );
        assert_eq!(host("https://ara.example/?q=%s"), "ara.example");
        assert_eq!(
            tidied(" Https://Ara.example/?Q=%s "),
            "https://Ara.example/?Q=%s"
        );
        let chosen = Settings {
            engine: CUSTOM.to_owned(),
            engine_url: "https://ara.example/?q=%s".to_owned(),
            ..Settings::default()
        };
        assert_eq!(own_engine(&chosen), Some("https://ara.example/?q=%s"));
        // Chosen without an address that works: none of its own.
        let broken = Settings {
            engine_url: "ara".to_owned(),
            ..chosen
        };
        assert_eq!(own_engine(&broken), None);
    }
}
