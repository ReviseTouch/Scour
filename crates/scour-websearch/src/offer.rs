//! The row at the end of the list that takes the query to the web.

use crate::calc::evaluate;

/// Below this many files and applications found, the words are offered to a
/// search engine.
pub const FEW: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// "Search the web for …", with the words.
    Search(String),
    /// "Open …", with the address, `https://` added when it was left out.
    Open(String),
}

/// What the row offers for `query` when `found` things matched it: an
/// address typed whole is opened, few matches send plain words to a search
/// engine. A sum, a filter or a pattern is a question for Scour, not the web.
pub fn offer(query: &str, found: usize) -> Option<Offer> {
    let words = query.trim();
    if words.is_empty() {
        return None;
    }
    if let Some(url) = address(words) {
        return Some(Offer::Open(url));
    }
    let scour_syntax = words.contains([':', '*', '?', '|', '<', '>', '\\'])
        || words.starts_with(['/', '~', '!', '.'])
        || evaluate(words).is_some();
    (found < FEW && !scour_syntax).then(|| Offer::Search(words.to_owned()))
}

/// The address `text` names when it is one: `http(s)://` and no space, or a
/// host whose last label is a common top-level domain — so `rapor.pdf` and
/// `yedek.zip` stay file names.
pub fn address(text: &str) -> Option<String> {
    let text = text.trim();
    if text.contains(char::is_whitespace) || text.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    if let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    {
        return (!rest.is_empty()).then(|| text.to_owned());
    }
    let host = lower.split(['/', '?', '#']).next()?;
    let host = host
        .rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map_or(host, |(h, _)| h);
    let labels: Vec<&str> = host.split('.').collect();
    let good = labels.len() >= 2
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && TLDS.contains(labels.last()?);
    good.then(|| format!("https://{text}"))
}

/// Top-level domains common enough to be typed; none that is also a file's
/// extension (`zip`, `mov`, `pdf`), which a file name would trip.
const TLDS: &[&str] = &[
    "com", "org", "net", "edu", "gov", "mil", "int", "info", "biz", "io", "dev", "app", "ai", "co",
    "me", "tv", "fm", "tr", "de", "fr", "uk", "nl", "eu", "us", "ru", "jp", "cn", "in", "it", "es",
    "ch", "at", "be", "se", "no", "fi", "dk", "pl", "cz", "gr", "pt", "ca", "au", "br", "az", "kz",
    "xyz", "online", "site", "tech", "blog", "news", "shop", "store", "wiki", "page",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_matches_offer_the_words_and_many_do_not() {
        assert_eq!(
            offer("hava durumu", 0),
            Some(Offer::Search("hava durumu".into()))
        );
        assert_eq!(offer("  rapor ", 4), Some(Offer::Search("rapor".into())));
        assert_eq!(offer("rapor", FEW), None);
        assert_eq!(offer("", 0), None);
        for q in ["ext:pdf", "*.jpg", "~/x", "!tmp", "a|b", "2+2", ":.pdf"] {
            assert_eq!(offer(q, 0), None, "{q}");
        }
    }

    #[test]
    fn an_address_typed_whole_is_opened_and_a_file_name_is_not() {
        assert_eq!(
            offer("github.com/ReviseTouch", 99),
            Some(Offer::Open("https://github.com/ReviseTouch".into()))
        );
        assert_eq!(
            address("https://x.y/z?q=1").as_deref(),
            Some("https://x.y/z?q=1")
        );
        assert_eq!(
            address("e-devlet.gov.tr").as_deref(),
            Some("https://e-devlet.gov.tr")
        );
        assert_eq!(
            address("localhost.dev:8080/a").as_deref(),
            Some("https://localhost.dev:8080/a")
        );
        for q in [
            "rapor.pdf",
            "yedek.zip",
            "video.mov",
            "a b.com",
            "com",
            ".com",
            "http://",
            "notlar.txt",
        ] {
            assert_eq!(address(q), None, "{q}");
        }
    }
}
