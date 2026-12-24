//! Missed calls, where people stand while nothing is typed (docs/ANDROID.md
//! §10): who called, how often and when, from the call log — read only,
//! once the person chose it and Android allowed it; or, with no permission,
//! how many, from the phone app's notification the listener counts. A tap
//! dials back, as a person's row does; a call made or answered since, or
//! the phone app's list seen, and it is gone.

use crate::book::{self, Act};
use crate::found;
use crate::people;
use crate::settings::{MISSED, Settings};
use crate::text::Words;
use crate::web::{Does, Row};
use crate::{Line, PersonRow, Phone, Sheet, State, open_sheet, show, with};
use scour_device::{Call, Contact};
use slint::ComponentHandle;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How far back the log is read: a call missed a week ago and never seen
/// is no longer waiting.
pub(crate) const WEEK_MS: i64 = 7 * 24 * 3600 * 1000;
/// The log read again this often while the window is in front: without
/// Java there is no observer.
pub(crate) const AGAIN: Duration = Duration::from_secs(15);
/// The rows at most, as the people's block.
pub(crate) const ROWS: usize = 3;

#[derive(Default)]
pub(crate) struct Calls {
    /// Who waits, the newest first.
    pub waiting: Vec<Missed>,
    /// The phone app's missed-call notifications' count, as last asked.
    pub counted: u32,
    /// The permission, as last asked of the system.
    pub allowed: bool,
    may_again: bool,
    reading: bool,
    read: Option<Instant>,
    /// The window was in front at the last tick: back in front, the log is
    /// read at once.
    front: bool,
    /// The rows shown, by `PersonRow::at`: an index into `waiting`, and
    /// the book's person when it is one.
    shown: Vec<(usize, Option<usize>)>,
}

impl Calls {
    pub fn new(allowed: bool) -> Calls {
        Calls {
            allowed,
            front: true,
            ..Calls::default()
        }
    }
}

/// A caller whose missed calls wait: every one since they were last spoken
/// with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Missed {
    /// As the log keeps it; empty for a number not given.
    pub number: String,
    /// The name the phone app kept with the newest.
    pub name: String,
    pub times: u32,
    /// The newest, in milliseconds since 1970.
    pub last: i64,
}

/// Who a number is, for telling calls apart: its last ten digits, so
/// `+90 532 …` and `0532 …` are one.
pub(crate) fn key_of(number: &str) -> String {
    let d: Vec<char> = number.chars().filter(char::is_ascii_digit).collect();
    d[d.len().saturating_sub(10)..].iter().collect()
}

fn key(c: &Call) -> String {
    if c.shown {
        key_of(&c.number)
    } else {
        String::new()
    }
}

/// The missed calls still waiting among `calls`: missed, not yet seen in
/// the phone app, and after the last call answered or made with that number.
/// A caller's are one, the newest first.
pub(crate) fn waiting(calls: &[Call]) -> Vec<Missed> {
    let mut spoke: HashMap<String, i64> = HashMap::new();
    for c in calls.iter().filter(|c| matches!(c.kind, 1 | 2 | 7)) {
        let k = key(c);
        if !k.is_empty() {
            let t = spoke.entry(k).or_insert(i64::MIN);
            *t = (*t).max(c.at);
        }
    }
    let mut missed: Vec<&Call> = calls
        .iter()
        .filter(|c| c.kind == 3 && c.new && spoke.get(&key(c)).is_none_or(|&t| c.at > t))
        .collect();
    missed.sort_by_key(|c| std::cmp::Reverse(c.at));
    let mut out: Vec<Missed> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for c in missed {
        let k = key(c);
        if let Some(&i) = at.get(&k) {
            out[i].times += 1;
            if out[i].name.is_empty() {
                out[i].name.clone_from(&c.name);
            }
            continue;
        }
        at.insert(k, out.len());
        out.push(Missed {
            number: if c.shown {
                c.number.clone()
            } else {
                String::new()
            },
            name: c.name.clone(),
            times: 1,
            last: c.at,
        });
    }
    out
}

/// The person in the book a number is theirs.
pub(crate) fn person(all: &[Contact], number: &str) -> Option<usize> {
    let k = key_of(number);
    if k.is_empty() {
        return None;
    }
    all.iter()
        .position(|c| c.phones.iter().any(|p| key_of(p) == k))
}

/// The missed calls waiting from `c`, when there are.
pub(crate) fn of<'a>(calls: &'a Calls, c: &Contact) -> Option<&'a Missed> {
    calls.waiting.iter().find(|m| {
        let k = key_of(&m.number);
        !k.is_empty() && c.phones.iter().any(|p| key_of(p) == k)
    })
}

/// A row's second place: `Missed · 2 times · 12 min ago`.
pub(crate) fn note(m: &Missed, now: i64, t: &Words) -> String {
    let mut parts = vec![t.get("Missed")];
    if m.times > 1 {
        parts.push(t.with("{n} times", &[("n", &m.times.to_string())]));
    }
    parts.push(found::ago(now, m.last / 1000, t));
    parts.join(" · ")
}

/// Whether who called is shown: chosen, and the log may be read.
fn who(s: &State) -> bool {
    s.settings.missed == MISSED[0] && s.calls.allowed
}

/// The block's rows, while nothing is typed: who called, the newest lowest,
/// each as their row in the book when they are in it.
pub(crate) fn rows(s: &mut State) -> Vec<PersonRow> {
    s.calls.shown.clear();
    if !who(s) || !s.query.trim().is_empty() || s.pick.is_some() {
        return Vec::new();
    }
    let now = crate::now();
    let book = s.settings.contacts && s.book.allowed;
    let mut out = Vec::new();
    for (i, m) in s.calls.waiting.iter().enumerate().take(ROWS) {
        let at = out.len();
        let p = if book {
            person(&s.book.people.all, &m.number)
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
            None => {
                let name = if !m.name.is_empty() {
                    m.name.clone()
                } else if !m.number.is_empty() {
                    m.number.clone()
                } else {
                    s.words.get("Private number")
                };
                let initials = if m.name.is_empty() {
                    "#".to_owned()
                } else {
                    people::initials(&m.name)
                };
                PersonRow {
                    at: at as i32,
                    name: name.into(),
                    initials: initials.into(),
                    detail: "".into(),
                    warn: false,
                    badges: crate::model(Vec::new()),
                }
            }
        };
        r.detail = note(m, now, &s.words).into();
        r.warn = true;
        out.push(r);
        s.calls.shown.push((i, p));
    }
    // The newest lowest, under the thumb.
    out.reverse();
    out
}

/// The line that counts them, when no row says who: how many the phone
/// app's notification says, a tap opening its list.
pub(crate) fn line(s: &State) -> Option<Row> {
    let n = s.calls.counted;
    if n == 0
        || s.settings.missed == MISSED[2]
        || !s.query.trim().is_empty()
        || s.pick.is_some()
        || (who(s) && !s.calls.waiting.is_empty())
    {
        return None;
    }
    let t = &s.words;
    Some(Row {
        line: Line {
            kind: 7,
            title: if n == 1 {
                t.get("1 missed call")
            } else {
                t.with("{n} missed calls", &[("n", &n.to_string())])
            }
            .into(),
            detail: t.get("See them in the phone app").into(),
        },
        does: Does::Calls,
    })
}

/// A caller's row tapped: the dialler with their number; the call is the
/// person's to make. A number not given has only the phone app's list.
pub(crate) fn tap(at: usize) {
    let Some(Some(number)) = with(|s| {
        let &(i, _) = s.calls.shown.get(at)?;
        Some(s.calls.waiting.get(i)?.number.clone())
    }) else {
        return;
    };
    book::run(&if number.is_empty() {
        Act::Calls
    } else {
        Act::Dial(number)
    });
}

/// A caller's circle tapped: their card when they are in the book, else
/// what can be done.
pub(crate) fn card(w: &Phone, at: usize) {
    match with(|s| s.calls.shown.get(at).copied()).flatten() {
        Some((_, Some(p))) => book::open_person(w, p),
        Some((_, None)) => held(w, at),
        None => {}
    }
}

/// A caller held: what can be done, as a person's menu offers it.
pub(crate) fn held(w: &Phone, at: usize) {
    let Some(Some((title, items))) = with(|s| {
        let &(i, p) = s.calls.shown.get(at)?;
        let m = s.calls.waiting.get(i)?;
        let t = &s.words;
        let c = p.and_then(|p| s.book.people.all.get(p));
        let mut items = Vec::new();
        let n = &m.number;
        if !n.is_empty() {
            items.push((
                t.with("Call {number}", &[("number", n)]),
                Act::Dial(n.clone()),
            ));
            items.push((t.get("Send a message"), Act::Sms(n.clone())));
            if c.is_some_and(|c| {
                c.accounts
                    .iter()
                    .any(|a| a.kind.starts_with("com.whatsapp"))
            }) {
                items.push((t.get("Write on WhatsApp"), Act::WhatsApp(n.clone())));
            }
        }
        items.push((t.get("Open the call log"), Act::Calls));
        if let Some(c) = c {
            items.push((t.get("Open in contacts"), Act::Open(c.id, c.lookup.clone())));
        }
        if !n.is_empty() {
            items.push((t.get("Copy the number"), Act::Copy(n.clone())));
        }
        let title = c.map_or_else(
            || {
                if n.is_empty() {
                    t.get("Private number")
                } else {
                    n.clone()
                }
            },
            |c| c.name.clone(),
        );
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

/// Reads the log on a thread when who called is shown, and shows the
/// screen again when who waits changed.
pub(crate) fn load(w: &Phone) {
    let go = with(|s| {
        let go = who(s) && !s.calls.reading && s.pick.is_none();
        s.calls.reading |= go;
        go
    });
    if go != Some(true) {
        return;
    }
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let begun = Instant::now();
        let since = crate::now() * 1000 - WEEK_MS;
        let waiting = scour_device::calls(since).map(|c| (c.len(), waiting(&c)));
        // How many alone: who called is not the log's.
        match &waiting {
            Ok((n, m)) => eprintln!(
                "scour: {n} calls read, {} callers waiting, in {} ms",
                m.len(),
                begun.elapsed().as_millis()
            ),
            Err(e) => eprintln!("scour: the call log was not read: {e}"),
        }
        let waiting = waiting.map(|(_, m)| m);
        let _ = weak.upgrade_in_event_loop(move |w| {
            let changed = with(|s| {
                s.calls.reading = false;
                s.calls.read = Some(Instant::now());
                let Ok(waiting) = waiting else {
                    return false;
                };
                if !who(s) || waiting == s.calls.waiting {
                    return false;
                }
                s.calls.waiting = waiting;
                true
            });
            if changed == Some(true) {
                show(&w);
            }
        });
    });
}

/// The log read on this thread: the desktop's drawing, which does not wait.
pub(crate) fn load_now(s: &mut State) {
    s.calls.counted = scour_device::missed_waiting();
    if who(s) {
        let since = crate::now() * 1000 - WEEK_MS;
        s.calls.waiting = waiting(&scour_device::calls(since).unwrap_or_default());
        s.calls.read = Some(Instant::now());
    }
}

/// The listener's counts changed: the phone app's count read again, and
/// the log with it when that count moved — a call missed, or seen.
pub(crate) fn rang(w: &Phone) {
    let Some(moved) = with(|s| {
        let n = scour_device::missed_waiting();
        std::mem::replace(&mut s.calls.counted, n) != n
    }) else {
        return;
    };
    if moved {
        load(w);
        show(w);
    }
}

/// As `book::seen`, for the call log: a grant after none chooses who
/// called. Whether anything changed, to be saved.
pub(crate) fn seen(settings: &mut Settings, allowed: bool) -> bool {
    if allowed == settings.calls_granted {
        return false;
    }
    settings.calls_granted = allowed;
    if allowed {
        settings.missed = MISSED[0].to_owned();
        settings.calls_refused = false;
    }
    true
}

/// Every `TICK`: whether the permission changed meanwhile, and the log read
/// again when old, or at once when the window is back in front.
pub(crate) fn ticked(w: &Phone, allowed: bool, front: bool) {
    let Some((changed, due)) = with(|s| {
        let mut changed = s.calls.allowed != allowed;
        s.calls.allowed = allowed;
        if seen(&mut s.settings, allowed) {
            s.settings.save(&s.home);
            changed = true;
        }
        if s.settings.missed == MISSED[0] && !allowed {
            let again = scour_device::may_ask_calls_again();
            if again && !s.settings.calls_refused {
                s.settings.calls_refused = true;
                s.settings.save(&s.home);
            }
            changed |= again != s.calls.may_again;
            s.calls.may_again = again;
        }
        if !who(s) && !s.calls.waiting.is_empty() {
            s.calls.waiting.clear();
            changed = true;
        }
        let back = front && !std::mem::replace(&mut s.calls.front, front);
        let due = who(s)
            && front
            && !s.calls.reading
            && (back || s.calls.read.is_none_or(|t| t.elapsed() > AGAIN));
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

/// The setting chosen, by its place: who called asks the system first —
/// its own window, or after a second refusal the app's page in the
/// settings.
pub(crate) fn chose(w: &Phone, i: usize) {
    let Some(how) = MISSED.get(i) else {
        return;
    };
    let Some((ask, page)) = with(|s| {
        s.settings.missed = (*how).to_owned();
        let allowed = scour_device::calls_allowed();
        s.calls.allowed = allowed;
        if !who(s) {
            s.calls.waiting.clear();
        }
        let ask = i == 0 && !allowed;
        let page = ask && s.settings.calls_refused && !scour_device::may_ask_calls_again();
        s.settings.save(&s.home);
        (ask, page)
    }) else {
        return;
    };
    if page {
        let _ = scour_device::app_settings();
    } else if ask {
        let _ = scour_device::ask_calls();
    } else {
        load(w);
    }
    show(w);
}

/// What the setting's note says.
pub(crate) fn said(s: &State) -> String {
    let t = &s.words;
    match s.settings.missed.as_str() {
        "off" => String::new(),
        "who" if s.calls.allowed => t.get("Who called, how often and when, from the call log, until seen or called back. Read only; nothing leaves the phone."),
        "who" if !s.settings.calls_refused => t.get("Not allowed yet. Tapping Who called asks."),
        "who" if scour_device::may_ask_calls_again() => t.get("Not allowed. Tapping Who called asks once more."),
        "who" => t.get("Not allowed. The app's page in the phone's settings gives it: Permissions, Call logs."),
        _ if s.settings.badges && s.belled => t.get("How many, from the phone app's notification; who is not read."),
        _ => t.get("Needs the notifications counted on icons, above."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(number: &str, minutes: i64, kind: u32, new: bool) -> Call {
        Call {
            number: number.into(),
            name: String::new(),
            at: 1_000_000_000 + minutes * 60_000,
            kind,
            new,
            shown: !number.is_empty(),
        }
    }

    #[test]
    fn a_missed_call_waits_until_seen_or_spoken_with_since() {
        let log = [
            // Called twice, the second time written another way.
            call("+90 555 010 20 30", 1, 3, true),
            call("0555 010 20 30", 5, 3, true),
            // Missed, then called back.
            call("0532 000 11 22", 2, 3, true),
            call("05320001122", 3, 2, false),
            // Missed after being spoken with: waits.
            call("0544 111 22 33", 1, 1, false),
            call("0544 111 22 33", 4, 3, true),
            // Seen in the phone app.
            call("0505 999 88 77", 6, 3, false),
            // No number given.
            call("", 7, 3, true),
            // Turned down: not missed, and not spoken with.
            call("0533 123 45 67", 8, 5, true),
        ];
        let w = waiting(&log);
        let said: Vec<(&str, u32)> = w.iter().map(|m| (m.number.as_str(), m.times)).collect();
        assert_eq!(
            said,
            [("", 1), ("0555 010 20 30", 2), ("0544 111 22 33", 1)]
        );
        assert_eq!(w[1].last, log[1].at);
    }

    #[test]
    fn a_number_is_one_whatever_its_prefix() {
        assert_eq!(key_of("+90 (532) 000-11-22"), key_of("05320001122"));
        assert_eq!(key_of("112"), "112");
        assert_eq!(key_of(""), "");
        let c = Contact {
            phones: vec!["+905320001122".into()],
            ..Contact::default()
        };
        assert_eq!(person(std::slice::from_ref(&c), "0532 000 11 22"), Some(0));
        assert_eq!(person(&[c], ""), None);
    }

    #[test]
    fn the_call_log_is_only_read() {
        const READS: &[&str] = &[
            "android/content/Intent",
            "android/net/Uri",
            "getContentResolver",
            "parse",
            "setDataAndType",
        ];
        let code = include_str!("../../../crates/scour-device/src/android/calls.rs");
        let called: Vec<&str> = code
            .split("jni_str!(\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(
            called.contains(&"getContentResolver"),
            "the reader was not found"
        );
        for name in called {
            assert!(
                READS.contains(&name),
                "a new Java call in the reader: {name}"
            );
        }
        assert!(
            code.contains("query("),
            "the log is read through the book's query"
        );
        assert!(!code.contains("insert") && !code.contains("delete") && !code.contains("update"));
        let manifest = include_str!("../android/AndroidManifest.xml");
        assert!(manifest.contains("android.permission.READ_CALL_LOG"));
        assert!(!manifest.contains("WRITE_CALL_LOG"));
    }
}
