//! The messages not yet read, beside the missed calls while nothing is
//! typed (docs/ANDROID.md §10): who wrote, how many and when, from the
//! phone's store of messages — their sender and time only, never their
//! words — once the person chose it and Android allowed it; or, with no
//! permission, how many, from the messaging app's notification the listener
//! counts. A tap opens the conversation; read in the messaging app, and it
//! is gone.

use crate::book::{self, Act};
use crate::calls::{AGAIN, ROWS, WEEK_MS, key_of, person};
use crate::found;
use crate::people;
use crate::settings::{MISSED, Settings};
use crate::text::Words;
use crate::web::{Does, Row};
use crate::{Line, PersonRow, Phone, Sheet, State, open_sheet, show, with};
use scour_device::{Contact, Text};
use slint::ComponentHandle;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Texts {
    /// Who wrote, the newest first.
    pub waiting: Vec<Unread>,
    /// The messaging app's notifications' count, as last asked.
    pub counted: u32,
    /// The permission, as last asked of the system.
    pub allowed: bool,
    may_again: bool,
    reading: bool,
    read: Option<Instant>,
    /// The window was in front at the last tick.
    front: bool,
    /// The rows shown, by `PersonRow::at`: an index into `waiting`, and
    /// the book's person when it is one.
    shown: Vec<(usize, Option<usize>)>,
}

impl Texts {
    pub fn new(allowed: bool) -> Texts {
        Texts {
            allowed,
            front: true,
            ..Texts::default()
        }
    }
}

/// A sender whose messages wait to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unread {
    /// As the store keeps it: a number, or the name a sender gives itself.
    pub from: String,
    pub times: u32,
    /// The newest, in milliseconds since 1970.
    pub last: i64,
}

/// Who a sender is: a number's last ten digits; a name, as it is written.
fn key(from: &str) -> String {
    if dialable(from) {
        key_of(from)
    } else {
        from.to_lowercase()
    }
}

/// A number one can write back to: digits, and none of a name's letters.
fn dialable(from: &str) -> bool {
    from.chars().any(|c| c.is_ascii_digit()) && !from.chars().any(char::is_alphabetic)
}

/// The senders among `texts`, each once, the newest first.
pub(crate) fn waiting(texts: &[Text]) -> Vec<Unread> {
    let mut sorted: Vec<&Text> = texts.iter().filter(|t| !t.from.trim().is_empty()).collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.at));
    let mut out: Vec<Unread> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for t in sorted {
        let k = key(&t.from);
        if let Some(&i) = at.get(&k) {
            out[i].times += 1;
            continue;
        }
        at.insert(k, out.len());
        out.push(Unread {
            from: t.from.trim().to_owned(),
            times: 1,
            last: t.at,
        });
    }
    out
}

/// The messages waiting from `c`, when there are.
pub(crate) fn of<'a>(texts: &'a Texts, c: &Contact) -> Option<&'a Unread> {
    texts.waiting.iter().find(|u| {
        let k = key_of(&u.from);
        dialable(&u.from) && !k.is_empty() && c.phones.iter().any(|p| key_of(p) == k)
    })
}

/// A row's second place: `Unread message · 12 min ago`, or `3 unread
/// messages · …`.
pub(crate) fn note(u: &Unread, now: i64, t: &Words) -> String {
    let what = if u.times == 1 {
        t.get("Unread message")
    } else {
        t.with("{n} unread messages", &[("n", &u.times.to_string())])
    };
    format!("{what} · {}", found::ago(now, u.last / 1000, t))
}

/// Whether who wrote is shown: chosen, and the store may be read.
fn who(s: &State) -> bool {
    s.settings.texts == MISSED[0] && s.texts.allowed
}

/// The block's rows, while nothing is typed: who wrote, the newest lowest,
/// each as their row in the book when they are in it.
pub(crate) fn rows(s: &mut State) -> Vec<PersonRow> {
    s.texts.shown.clear();
    if !who(s) || !s.query.trim().is_empty() || s.pick.is_some() {
        return Vec::new();
    }
    let now = crate::now();
    let book = s.settings.contacts && s.book.allowed;
    let mut out = Vec::new();
    for (i, u) in s.texts.waiting.iter().enumerate().take(ROWS) {
        let at = out.len();
        let p = if book && dialable(&u.from) {
            person(&s.book.people.all, &u.from)
        } else {
            None
        };
        let mut r = match p {
            Some(k) => book::row(
                &s.book.people,
                &mut s.apps,
                &s.words,
                at,
                &s.book.people.all[k],
                &[],
            ),
            None => PersonRow {
                at: at as i32,
                name: u.from.as_str().into(),
                initials: if dialable(&u.from) {
                    "#".into()
                } else {
                    people::initials(&u.from).into()
                },
                detail: "".into(),
                warn: false,
                badges: crate::model(Vec::new()),
            },
        };
        r.detail = note(u, now, &s.words).into();
        r.warn = true;
        out.push(r);
        s.texts.shown.push((i, p));
    }
    out.reverse();
    out
}

/// The line that counts them, when no row says who: how many the messaging
/// app's notification says, a tap opening it.
pub(crate) fn line(s: &State) -> Option<Row> {
    let n = s.texts.counted;
    if n == 0
        || s.settings.texts == MISSED[2]
        || !s.query.trim().is_empty()
        || s.pick.is_some()
        || (who(s) && !s.texts.waiting.is_empty())
    {
        return None;
    }
    let t = &s.words;
    Some(Row {
        line: Line {
            kind: 8,
            title: if n == 1 {
                t.get("1 unread message")
            } else {
                t.with("{n} unread messages", &[("n", &n.to_string())])
            }
            .into(),
            detail: t.get("See them in the messaging app").into(),
        },
        does: Does::Texts,
    })
}

/// What a row opens: the conversation with a number; the messaging app for
/// a sender that gives a name, which cannot be written to.
fn opens(from: &str) -> Act {
    if dialable(from) {
        Act::Sms(from.to_owned())
    } else {
        Act::Texts
    }
}

/// A sender's row tapped: their conversation.
pub(crate) fn tap(at: usize) {
    let Some(Some(from)) = with(|s| {
        let &(i, _) = s.texts.shown.get(at)?;
        Some(s.texts.waiting.get(i)?.from.clone())
    }) else {
        return;
    };
    book::run(&opens(&from));
}

/// A sender's circle tapped: their card when they are in the book, else
/// what can be done.
pub(crate) fn card(w: &Phone, at: usize) {
    match with(|s| s.texts.shown.get(at).copied()).flatten() {
        Some((_, Some(p))) => book::open_person(w, p),
        Some((_, None)) => held(w, at),
        None => {}
    }
}

/// A sender held: what can be done.
pub(crate) fn held(w: &Phone, at: usize) {
    let Some(Some((title, items))) = with(|s| {
        let &(i, p) = s.texts.shown.get(at)?;
        let u = s.texts.waiting.get(i)?;
        let t = &s.words;
        let c = p.and_then(|p| s.book.people.all.get(p));
        let mut items = Vec::new();
        let n = &u.from;
        if dialable(n) {
            items.push((t.get("Send a message"), Act::Sms(n.clone())));
            items.push((
                t.with("Call {number}", &[("number", n)]),
                Act::Dial(n.clone()),
            ));
        }
        items.push((t.get("Open the messages"), Act::Texts));
        if let Some(c) = c {
            items.push((t.get("Open in contacts"), Act::Open(c.id, c.lookup.clone())));
        }
        if dialable(n) {
            items.push((t.get("Copy the number"), Act::Copy(n.clone())));
        }
        let title = c.map_or_else(|| n.clone(), |c| c.name.clone());
        Some((title, items))
    }) else {
        return;
    };
    open_sheet(
        w,
        title,
        items
            .into_iter()
            .map(|(l, a)| (l, Sheet::Person(a)))
            .collect(),
    );
}

/// Reads the store on a thread when who wrote is shown, and shows the
/// screen again when who waits changed.
pub(crate) fn load(w: &Phone) {
    let go = with(|s| {
        let go = who(s) && !s.texts.reading && s.pick.is_none();
        s.texts.reading |= go;
        go
    });
    if go != Some(true) {
        return;
    }
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let begun = Instant::now();
        let since = crate::now() * 1000 - WEEK_MS;
        let waiting = scour_device::unread_texts(since).map(|t| (t.len(), waiting(&t)));
        // How many alone: who wrote is not the log's.
        match &waiting {
            Ok((n, u)) => eprintln!(
                "scour: {n} unread messages, {} senders, in {} ms",
                u.len(),
                begun.elapsed().as_millis()
            ),
            Err(e) => eprintln!("scour: the messages were not read: {e}"),
        }
        let waiting = waiting.map(|(_, u)| u);
        let _ = weak.upgrade_in_event_loop(move |w| {
            let changed = with(|s| {
                s.texts.reading = false;
                s.texts.read = Some(Instant::now());
                let Ok(waiting) = waiting else {
                    return false;
                };
                if !who(s) || waiting == s.texts.waiting {
                    return false;
                }
                s.texts.waiting = waiting;
                true
            });
            if changed == Some(true) {
                show(&w);
            }
        });
    });
}

/// The store read on this thread: the desktop's drawing, which does not
/// wait.
pub(crate) fn load_now(s: &mut State) {
    s.texts.counted = scour_device::texts_waiting();
    if who(s) {
        let since = crate::now() * 1000 - WEEK_MS;
        s.texts.waiting = waiting(&scour_device::unread_texts(since).unwrap_or_default());
        s.texts.read = Some(Instant::now());
    }
}

/// The listener's counts changed: the messaging app's count read again, and
/// the store with it when that count moved — a message come, or read.
pub(crate) fn rang(w: &Phone) {
    let Some(moved) = with(|s| {
        let n = scour_device::texts_waiting();
        std::mem::replace(&mut s.texts.counted, n) != n
    }) else {
        return;
    };
    if moved {
        load(w);
        show(w);
    }
}

/// As `calls::seen`, for the messages: a grant after none chooses who
/// wrote. Whether anything changed, to be saved.
pub(crate) fn seen(settings: &mut Settings, allowed: bool) -> bool {
    if allowed == settings.texts_granted {
        return false;
    }
    settings.texts_granted = allowed;
    if allowed {
        settings.texts = MISSED[0].to_owned();
        settings.texts_refused = false;
    }
    true
}

/// Every `TICK`: whether the permission changed meanwhile, and the store
/// read again when old, or at once when the window is back in front.
pub(crate) fn ticked(w: &Phone, allowed: bool, front: bool) {
    let Some((changed, due)) = with(|s| {
        let mut changed = s.texts.allowed != allowed;
        s.texts.allowed = allowed;
        if seen(&mut s.settings, allowed) {
            s.settings.save(&s.home);
            changed = true;
        }
        if s.settings.texts == MISSED[0] && !allowed {
            let again = scour_device::may_ask_texts_again();
            if again && !s.settings.texts_refused {
                s.settings.texts_refused = true;
                s.settings.save(&s.home);
            }
            changed |= again != s.texts.may_again;
            s.texts.may_again = again;
        }
        if !who(s) && !s.texts.waiting.is_empty() {
            s.texts.waiting.clear();
            changed = true;
        }
        let back = front && !std::mem::replace(&mut s.texts.front, front);
        let due = who(s)
            && front
            && !s.texts.reading
            && (back || s.texts.read.is_none_or(|t| t.elapsed() > AGAIN));
        (changed, due)
    }) else {
        return;
    };
    if due {
        load(w);
    }
    if changed {
        show(w);
    }
}

/// The setting chosen, by its place: who wrote asks the system first —
/// its own window, or after a second refusal the app's page in the
/// settings.
pub(crate) fn chose(w: &Phone, i: usize) {
    let Some(how) = MISSED.get(i) else {
        return;
    };
    let Some((ask, page)) = with(|s| {
        s.settings.texts = (*how).to_owned();
        let allowed = scour_device::texts_allowed();
        s.texts.allowed = allowed;
        if !who(s) {
            s.texts.waiting.clear();
        }
        let ask = i == 0 && !allowed;
        let page = ask && s.settings.texts_refused && !scour_device::may_ask_texts_again();
        s.settings.save(&s.home);
        (ask, page)
    }) else {
        return;
    };
    if page {
        let _ = scour_device::app_settings();
    } else if ask {
        let _ = scour_device::ask_texts();
    } else {
        load(w);
    }
    show(w);
}

/// What the setting's note says.
pub(crate) fn said(s: &State) -> String {
    let t = &s.words;
    match s.settings.texts.as_str() {
        "off" => String::new(),
        "who" if s.texts.allowed => t.get("Who wrote, how often and when, until read in the messaging app. Never the messages' words; nothing leaves the phone."),
        "who" if !s.settings.texts_refused => t.get("Not allowed yet. Tapping Who wrote asks."),
        "who" if scour_device::may_ask_texts_again() => t.get("Not allowed. Tapping Who wrote asks once more."),
        "who" => t.get("Not allowed. The app's page in the phone's settings gives it: Permissions, SMS."),
        _ if s.settings.badges && s.belled => t.get("How many, from the messaging app's notification; who is not read."),
        _ => t.get("Needs the notifications counted on icons, above."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(from: &str, minutes: i64) -> Text {
        Text {
            from: from.into(),
            at: 1_000_000_000 + minutes * 60_000,
        }
    }

    #[test]
    fn a_sender_is_one_row_the_newest_first() {
        let inbox = [
            text("+90 555 010 20 30", 1),
            text("0555 010 20 30", 5),
            text("BANKAM", 3),
            text("Bankam", 4),
            text("", 9),
        ];
        let w = waiting(&inbox);
        let said: Vec<(&str, u32)> = w.iter().map(|u| (u.from.as_str(), u.times)).collect();
        assert_eq!(said, [("0555 010 20 30", 2), ("Bankam", 2)]);
        assert_eq!(w[0].last, inbox[1].at);
        assert!(matches!(opens("0555 010 20 30"), Act::Sms(_)));
        assert!(matches!(opens("Bankam"), Act::Texts));
        assert!(matches!(opens("TURKCELL1"), Act::Texts));
    }

    #[test]
    fn the_messages_words_are_never_read() {
        const READS: &[&str] = &[
            "android/content/Intent",
            "getContentResolver",
            "makeMainSelectorActivity",
        ];
        let code = include_str!("../../../crates/scour-device/src/android/texts.rs");
        let called: Vec<&str> = code
            .split("jni_str!(\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(called.contains(&"getContentResolver"));
        for name in called {
            assert!(
                READS.contains(&name),
                "a new Java call in the reader: {name}"
            );
        }
        // Who and when: the sender and the date, nothing else.
        assert!(code.contains(r#"&["address", "date"]"#));
        assert!(!code.contains("\"body\"") && !code.contains("\"subject\""));
        assert!(!code.contains("insert") && !code.contains("delete") && !code.contains("update"));
        let manifest = include_str!("../android/AndroidManifest.xml");
        assert!(manifest.contains("android.permission.READ_SMS"));
        assert!(!manifest.contains("SEND_SMS") && !manifest.contains("WRITE_SMS"));
    }
}
