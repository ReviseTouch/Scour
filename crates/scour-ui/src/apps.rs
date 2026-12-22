//! Which applications a query names, and in what order: the rule every face
//! draws its applications by, above the files or alone under `app:`.

use crate::lens;

/// How many stand above the files on a query of plain words.
pub const ABOVE: usize = 3;
/// How many `app:` lists: every one, near enough. They are all a face shows
/// under it, so a cut at sixty left T to Z out of `app:` alone.
pub const ONLY: usize = 400;
/// How many the phone's strip holds, above its files.
pub const STRIP: usize = 4;

/// What a query asks of the applications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Nothing: a filter, a path, a pattern — a question about files.
    No,
    /// Plain words: the few they name, above the files.
    Above(Vec<String>),
    /// `app:`: the applications alone, these words narrowing them.
    Only(Vec<String>),
}

/// What `query` asks of the applications. Words are folded as names are.
pub fn ask(query: &str) -> Ask {
    asked(query, 2)
}

/// What `query` asks on a phone, where the strip is how an application is
/// started: from the first letter, as a launcher's search answers.
pub fn ask_from_a_letter(query: &str) -> Ask {
    asked(query, 1)
}

/// `least` letters, all words together, before plain words name any.
fn asked(query: &str, least: usize) -> Ask {
    let mut words = Vec::new();
    let mut only = false;
    let mut other = false;
    for t in lens::terms(query) {
        let raw = &query[t.start..t.end];
        // `app:`, or `a:` and `a:krita` before they are written out. What
        // follows the colon narrows them as a word after a space does: the
        // window leaves the caret in the capsule, and `app:krita` listed
        // every application.
        let long = t
            .field
            .is_none()
            .then(|| crate::frame::short_kind(raw))
            .flatten();
        let short = long.as_deref().and_then(|l| l.strip_prefix("app:"));
        if (t.field == Some("app") || short.is_some()) && !t.not {
            only = true;
            let value = if t.field.is_some() {
                t.value.as_str()
            } else {
                short.unwrap_or_default()
            };
            words.extend(value.trim_matches('"').split_whitespace().map(fold));
            continue;
        }
        let plain = t.field.is_none()
            && !t.not
            && !raw.contains([':', '*', '?', '/', '\\', '|', '(', ')', '<', '>']);
        let value = t.value.trim();
        if plain && !value.is_empty() {
            words.extend(value.split_whitespace().map(fold));
        } else if !value.is_empty() || t.field.is_some() {
            other = true;
        }
    }
    if only {
        return Ask::Only(words);
    }
    // Alternatives are a question about files: `a|b` is cut into two terms.
    other |= query.contains('|');
    // One letter names too many to be worth the place of the first row.
    if other || words.is_empty() || words.iter().map(|w| w.chars().count()).sum::<usize>() < least {
        return Ask::No;
    }
    Ask::Above(words)
}

/// [`ask`], with the applications above the files switched off when `above`
/// is false — the person's setting. `app:` asks for them all the same.
pub fn ask_with(query: &str, above: bool) -> Ask {
    match ask(query) {
        Ask::Above(_) if !above => Ask::No,
        asked => asked,
    }
}

/// One application as the rule sees it.
#[derive(Debug, Clone, Copy)]
pub struct Named<'a> {
    pub name: &'a str,
    /// Its other names: an English name, keywords, a file's name.
    pub also: &'a [String],
    /// How often it was started from Scour, and when last (seconds).
    pub count: u32,
    pub last: i64,
}

/// How well `words` name it, higher better; `None` when one of them does
/// not. Each word is judged on its own and the weakest decides: the start
/// of the name, the start of one of its words, its initials, the start of
/// another name, and inside the name.
pub fn fit(words: &[String], name: &str, also: &[String]) -> Option<u32> {
    let whole = fold(name);
    let parts = pieces(name);
    let initials: String = parts.iter().filter_map(|p| p.chars().next()).collect();
    let others: Vec<Vec<String>> = also.iter().map(|a| pieces(a)).collect();
    let mut least = u32::MAX;
    for w in words {
        let long = w.chars().count() >= 3;
        let score = if whole.starts_with(w.as_str()) {
            100
        } else if parts.iter().any(|p| p.starts_with(w.as_str())) {
            80
        } else if w.chars().count() >= 2 && initials.starts_with(w.as_str()) {
            70
        } else if others.iter().flatten().any(|p| p.starts_with(w.as_str())) {
            50
        } else if long && whole.contains(w.as_str()) {
            30
        } else if long && also.iter().any(|a| fold(a).contains(w.as_str())) {
            20
        } else {
            return None;
        };
        least = least.min(score);
    }
    (least != u32::MAX).then_some(least)
}

/// Starts weighed by how recent they are: a program used daily last month
/// gives way to one used daily this week.
pub fn used(count: u32, last: i64, now: i64) -> u32 {
    let days = (now - last).max(0) / 86_400;
    let weight = match days {
        0..=3 => 100,
        4..=14 => 70,
        15..=90 => 50,
        _ => 30,
    };
    count.min(1000) * weight
}

/// The indices of `items` that `words` name, best first, at most `limit`.
/// The fit decides, then use, then the shorter name: `fire` puts Firefox
/// before Firefox Developer Edition. No words is every item, by use and then
/// in the alphabet's order, what `app:` alone lists: by length there, before
/// anything was started, Vim and Zed came first and the rest looked thrown.
pub fn order(words: &[String], items: &[Named], now: i64, limit: usize) -> Vec<usize> {
    order_with(words, items, now, limit, |_| None)
}

/// As [`order`], with one more way an item is named: `beside(i)` is item
/// `i`'s own score for these words, taken where the fit is lower or none.
pub fn order_with(
    words: &[String],
    items: &[Named],
    now: i64,
    limit: usize,
    beside: impl Fn(usize) -> Option<u32>,
) -> Vec<usize> {
    let shorter = !words.is_empty();
    let mut scored: Vec<(u32, u32, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let f = if words.is_empty() {
                0
            } else {
                match (fit(words, n.name, n.also), beside(i)) {
                    (Some(a), Some(b)) => a.max(b),
                    (a, b) => a.or(b)?,
                }
            };
            Some((f, used(n.count, n.last, now), i))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.cmp(&a.1))
            .then_with(|| {
                let len = |i: usize| items[i].name.chars().count();
                if shorter {
                    len(a.2).cmp(&len(b.2))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| fold(items[a.2].name).cmp(&fold(items[b.2].name)))
    });
    scored.into_iter().take(limit).map(|(_, _, i)| i).collect()
}

/// A name's words, folded: cut at anything not a letter or digit, and where
/// a lower-case letter meets a capital, so `balenaEtcher` is two.
fn pieces(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut lower_before = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                out.push(fold(&std::mem::take(&mut word)));
            }
            lower_before = false;
            continue;
        }
        if c.is_uppercase() && lower_before && !word.is_empty() {
            out.push(fold(&std::mem::take(&mut word)));
        }
        lower_before = c.is_lowercase();
        word.push(c);
    }
    if !word.is_empty() {
        out.push(fold(&word));
    }
    out
}

/// Folded as a typed name is matched: case aside, dotted and dotless i one.
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, 'İ' | 'I' | 'ı') {
                'i'
            } else {
                c
            }
        })
        .collect::<String>()
        .to_lowercase()
}

/// The line beside an application's name: what it is, then where it came
/// from when that is not the system's own packages, then a program file's
/// folder. `from` is already in the reader's language.
pub fn about(generic: &str, from: &str, installed: bool, folder: Option<&str>) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !generic.is_empty() {
        parts.push(generic);
    }
    // An installed one says so only when it says nothing else.
    if !installed || parts.is_empty() {
        parts.push(from);
    }
    if let Some(dir) = folder.filter(|d| !d.is_empty()) {
        parts.push(dir);
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_with_words_is_app_with_words() {
        assert_eq!(ask("a:chrome"), Ask::Only(vec!["chrome".into()]));
        assert_eq!(
            ask("A:Chr web"),
            Ask::Only(vec!["chr".into(), "web".into()])
        );
        assert_eq!(ask("!a:chrome"), Ask::No);
    }

    #[test]
    fn the_setting_takes_them_off_plain_words_and_leaves_app_alone() {
        assert!(matches!(ask_with("firefox", true), Ask::Above(_)));
        assert_eq!(ask_with("firefox", false), Ask::No);
        assert_eq!(ask_with("app:fire", false), Ask::Only(vec!["fire".into()]));
        assert_eq!(ask_with("ext:pdf", true), Ask::No);
    }

    #[test]
    fn the_line_beside_a_name_says_where_it_came_from_when_that_is_news() {
        assert_eq!(
            about("Web Browser", "Application", true, None),
            "Web Browser"
        );
        assert_eq!(about("", "Application", true, None), "Application");
        assert_eq!(
            about("Image Editor", "Flatpak", false, None),
            "Image Editor · Flatpak"
        );
        assert_eq!(
            about("", "Portable", false, Some("/opt/tools")),
            "Portable · /opt/tools"
        );
    }

    fn w(s: &str) -> Vec<String> {
        s.split_whitespace().map(fold).collect()
    }

    #[test]
    fn plain_words_ask_for_a_few_and_app_for_all() {
        assert_eq!(ask("fire"), Ask::Above(w("fire")));
        assert_eq!(ask("visual code"), Ask::Above(w("visual code")));
        assert_eq!(ask("İnkscape"), Ask::Above(vec!["inkscape".into()]));
        assert_eq!(ask("app: kri"), Ask::Only(w("kri")));
        assert_eq!(ask("app:kri"), Ask::Only(w("kri")));
        assert_eq!(ask("app:\"visual code\""), Ask::Only(w("visual code")));
        assert_eq!(ask("a:"), Ask::Only(vec![]));
        assert_eq!(ask("A: kri"), Ask::Only(w("kri")));
        assert_eq!(ask("s:"), Ask::No);
        assert_eq!(ask("uygulama:"), Ask::Only(vec![]));
        for q in [
            "",
            "f",
            "rapor ext:pdf",
            "*.pdf",
            "~/x",
            "!tmp",
            "a|b",
            "dm:7d",
            ":.pdf",
        ] {
            assert_eq!(ask(q), Ask::No, "{q}");
        }
    }

    #[test]
    fn a_phone_asks_from_the_first_letter_and_nothing_else_changes() {
        assert_eq!(ask_from_a_letter("w"), Ask::Above(w("w")));
        assert_eq!(ask_from_a_letter("İ"), Ask::Above(vec!["i".into()]));
        for q in [
            "fire",
            "app: kri",
            "",
            "rapor ext:pdf",
            "*.pdf",
            "!tmp",
            "a|b",
            ":.pdf",
        ] {
            assert_eq!(ask_from_a_letter(q), ask(q), "{q}");
        }
    }

    #[test]
    fn the_start_of_a_name_beats_a_word_inside_it_and_initials_count() {
        let none: Vec<String> = vec![];
        assert_eq!(fit(&w("fire"), "Firefox", &none), Some(100));
        assert_eq!(fit(&w("code"), "Visual Studio Code", &none), Some(80));
        assert_eq!(fit(&w("vsc"), "Visual Studio Code", &none), Some(70));
        assert_eq!(fit(&w("etch"), "balenaEtcher", &none), Some(80));
        assert_eq!(fit(&w("dosya"), "Files", &["Dosyalar".into()]), Some(50));
        assert_eq!(fit(&w("fox"), "Firefox", &none), Some(30));
        assert_eq!(fit(&w("vi"), "Firefox", &none), None);
        // Every word has to be there; the weakest decides.
        assert_eq!(fit(&w("vis cod"), "Visual Studio Code", &none), Some(80));
        assert_eq!(fit(&w("vis zz"), "Visual Studio Code", &none), None);
    }

    #[test]
    fn use_decides_between_equal_fits_and_recent_use_more() {
        let none: Vec<String> = vec![];
        let now = 100 * 86_400;
        let items = [
            Named {
                name: "Files",
                also: &none,
                count: 0,
                last: 0,
            },
            Named {
                name: "Firefox",
                also: &none,
                count: 3,
                last: now,
            },
            Named {
                name: "Fish",
                also: &none,
                count: 20,
                last: 0,
            },
            Named {
                name: "Gimp",
                also: &none,
                count: 99,
                last: now,
            },
        ];
        assert_eq!(order(&w("fi"), &items, now, 3), vec![2, 1, 0]);
        // Twenty starts long ago weigh less than twenty this week.
        assert!(used(20, 0, now) < used(20, now, now));
        // No words: every one, the used first.
        assert_eq!(order(&[], &items, now, 10), vec![3, 2, 1, 0]);
        assert_eq!(order(&w("fi"), &items, now, 1), vec![2]);
    }

    #[test]
    fn another_way_of_naming_ranks_by_its_own_score() {
        let none: Vec<String> = vec![];
        let items = [
            Named {
                name: "Firefox",
                also: &none,
                count: 0,
                last: 0,
            },
            Named {
                name: "Phone",
                also: &none,
                count: 0,
                last: 0,
            },
            Named {
                name: "Gimp",
                also: &none,
                count: 0,
                last: 0,
            },
        ];
        // `ara` names none of them; the phone answers it all the same.
        let dials = |i: usize| (i == 1).then_some(60);
        assert_eq!(order_with(&w("ara"), &items, 0, 4, dials), vec![1]);
        // Where the fit is higher it stands: `fi` begins Firefox.
        let low = |i: usize| (i == 2).then_some(10);
        assert_eq!(order_with(&w("fi"), &items, 0, 4, low), vec![0, 2]);
        assert_eq!(order(&w("ara"), &items, 0, 4), Vec::<usize>::new());
    }

    #[test]
    fn app_alone_before_anything_ran_is_the_alphabet_and_words_prefer_the_shorter() {
        let none: Vec<String> = vec![];
        let n = |name| Named {
            name,
            also: &none,
            count: 0,
            last: 0,
        };
        let items = [
            n("Zed"),
            n("CMake"),
            n("Meld"),
            n("Vim"),
            n("Deste"),
            n("Firefox Developer Edition"),
            n("Firefox"),
        ];
        let names = |ix: Vec<usize>| ix.into_iter().map(|i| items[i].name).collect::<Vec<_>>();
        assert_eq!(
            names(order(&[], &items, 0, 10)),
            [
                "CMake",
                "Deste",
                "Firefox",
                "Firefox Developer Edition",
                "Meld",
                "Vim",
                "Zed"
            ]
        );
        assert_eq!(
            names(order(&w("fire"), &items, 0, 10)),
            ["Firefox", "Firefox Developer Edition"]
        );
    }
}
