//! The search engines a person chooses among, by the addresses they answer.

/// One search engine. `{q}` in an address takes the words, encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Engine {
    /// Kept in the settings; never shown.
    pub id: &'static str,
    pub name: &'static str,
    search: &'static str,
    /// Answers in the OpenSearch suggestions form, `["words", ["…", …]]`.
    suggest: Option<&'static str>,
}

impl Engine {
    /// The page of results for `words`.
    pub fn search(&self, words: &str) -> String {
        self.search.replace("{q}", &encode(words.trim()))
    }

    /// Where to ask for suggestions as `words` are typed; `None` for an
    /// engine without them.
    pub fn suggest(&self, words: &str) -> Option<String> {
        self.suggest
            .map(|s| s.replace("{q}", &encode(words.trim())))
    }
}

/// The system's own search: on Android, whatever answers a web search —
/// usually the search app the phone came with. Not an engine of this table.
pub const SYSTEM: &str = "system";

/// What a new install searches with: the phone's own choice, so nothing is
/// decided for the person that the phone had not decided already.
pub const DEFAULT: &str = SYSTEM;

/// Searched with when the system's own search answers nothing.
pub const FALLBACK: &str = "duckduckgo";

pub const ENGINES: &[Engine] = &[
    Engine {
        id: "duckduckgo",
        name: "DuckDuckGo",
        search: "https://duckduckgo.com/?q={q}",
        suggest: Some("https://duckduckgo.com/ac/?q={q}&type=list"),
    },
    Engine {
        id: "google",
        name: "Google",
        search: "https://www.google.com/search?q={q}",
        suggest: Some(
            "https://suggestqueries.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q={q}",
        ),
    },
    Engine {
        id: "bing",
        name: "Bing",
        search: "https://www.bing.com/search?q={q}",
        suggest: Some("https://api.bing.com/osjson.aspx?query={q}"),
    },
    Engine {
        id: "brave",
        name: "Brave Search",
        search: "https://search.brave.com/search?q={q}",
        suggest: Some("https://search.brave.com/api/suggest?q={q}"),
    },
    Engine {
        id: "ecosia",
        name: "Ecosia",
        search: "https://www.ecosia.org/search?q={q}",
        suggest: Some("https://ac.ecosia.org/autocomplete?q={q}&type=list"),
    },
    Engine {
        id: "startpage",
        name: "Startpage",
        search: "https://www.startpage.com/do/search?q={q}",
        suggest: None,
    },
    Engine {
        id: "yandex",
        name: "Yandex",
        search: "https://yandex.com.tr/search/?text={q}",
        suggest: None,
    },
];

/// The engine kept under `id`; `None` for [`SYSTEM`] and for an id no longer
/// in the table.
pub fn engine(id: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|e| e.id == id)
}

/// Words as a query string carries them: letters, digits and `-_.~` as they
/// are, a space as `+`, every other byte of their UTF-8 as `%XX`.
pub fn encode(words: &str) -> String {
    let mut out = String::with_capacity(words.len() * 3);
    for b in words.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_reach_the_engine_whole() {
        let g = engine("google").unwrap();
        assert_eq!(
            g.search(" çay & şeker "),
            "https://www.google.com/search?q=%C3%A7ay+%26+%C5%9Feker"
        );
        assert_eq!(encode("a+b/c?d#e"), "a%2Bb%2Fc%3Fd%23e");
        assert!(engine(SYSTEM).is_none());
        assert!(engine(FALLBACK).is_some());
        assert!(engine("startpage").unwrap().suggest("x").is_none());
    }

    #[test]
    fn every_engine_is_named_once_and_answers_over_https() {
        let mut ids: Vec<_> = ENGINES.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ENGINES.len());
        assert!(!ids.contains(&SYSTEM));
        for e in ENGINES {
            assert!(
                e.search("x").starts_with("https://") && e.search.contains("{q}"),
                "{}",
                e.id
            );
            assert!(
                e.suggest("x").is_none_or(|s| s.starts_with("https://")),
                "{}",
                e.id
            );
        }
    }
}
