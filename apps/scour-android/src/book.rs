//! The address book on the screen: the people above the applications,
//! `contact:`'s list, a person's card and what it does, and the switch
//! that has the system ask for the permission. Who a query names and what
//! an account is called is `people.rs`; nothing here writes to the book.

use crate::apps::Apps;
use crate::people::{self, Ask, Mark, People};
use crate::settings::Settings;
use crate::text::Words;
use crate::{
    AccountLine, Badge, Card, CardAct, Choice, PersonRow, Phone, Sheet, State, Way, Welcome, model,
    open_sheet, show, with,
};
use scour_device::{Account, Contact, NumberKind};
use slint::ComponentHandle;
use std::time::{Duration, Instant};

/// The book read again this often while the app is open: without Java
/// there is no observer, and someone added meanwhile should be found.
const AGAIN: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct Book {
    pub people: People,
    /// Those shown, in the block or the list, by `PersonRow::at`.
    pub shown: Vec<usize>,
    /// The person whose card is open, and what its buttons and its lines do.
    pub open: Option<usize>,
    acts: Vec<Act>,
    ways: Vec<Way2>,
    /// The numbers offered above a row, while they are.
    choices: Vec<String>,
    /// The permission, as last asked of the system.
    pub allowed: bool,
    /// Whether the system would show its window again, as last seen: a
    /// change is a no just given.
    may_again: bool,
    reading: bool,
    /// How many the query names in all, before a list's cut.
    pub total: usize,
}

impl Book {
    pub fn new(allowed: bool) -> Book {
        Book {
            allowed,
            ..Book::default()
        }
    }
}

/// A line of the card and what its tap and its hold offer.
#[derive(Debug, Clone)]
struct Way2 {
    tap: Act,
    held: Vec<(String, Act)>,
}

/// What a person's button does. A call is dialled, not made; a message is
/// begun, not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    Dial(String),
    Sms(String),
    WhatsApp(String),
    Mail(String),
    Open(i64, String),
    Copy(String),
    /// The phone app's list of calls.
    Calls,
    /// The messaging app.
    Texts,
}

impl Act {
    fn kind(&self) -> &'static str {
        match self {
            Act::Dial(_) => "a call",
            Act::Sms(_) => "a message",
            Act::WhatsApp(_) => "WhatsApp",
            Act::Mail(_) => "a mail",
            Act::Open(..) => "the contacts app",
            Act::Copy(_) => "a copy",
            Act::Calls => "the call log",
            Act::Texts => "the messages",
        }
    }
}

/// The glyphs of the card's buttons, on the 24 grid.
const PHONE: &str = "M6.6 3.5h3l1.5 4-2 1.3a11 11 0 0 0 6 6l1.3-2 4 1.5v3a1.5 1.5 0 0 1-1.6 1.5A16.5 16.5 0 0 1 5 5.1 1.5 1.5 0 0 1 6.6 3.5z";
const SMS: &str = "M4 5.5h16v10H9.5L5 19.5v-4H4z";
const CHAT: &str = "M12 3.5a8.5 8.5 0 0 0-7.4 12.7L3.5 20.5l4.4-1.1A8.5 8.5 0 1 0 12 3.5z";
const MAIL: &str = "M3.5 6h17v12h-17zM3.5 6.5l8.5 6.5 8.5-6.5";
const BOOK: &str = "M6 3.5h12a1 1 0 0 1 1 1v15a1 1 0 0 1-1 1H6zM10 10a2 2 0 1 0 4 0a2 2 0 1 0-4 0M8.5 16c.5-1.6 1.9-2.5 3.5-2.5s3 .9 3.5 2.5M4 7.5h3M4 12h3M4 16.5h3";

/// The people of the query: the block above the applications, or
/// `contact:`'s list; whether it is that list; how many it names in all.
pub(crate) fn rows(s: &mut State) -> (Vec<PersonRow>, Vec<PersonRow>, bool, usize) {
    let ask = people::ask(&s.query);
    let only = matches!(ask, Ask::Only { .. });
    if !s.settings.contacts || !s.book.allowed {
        s.book.shown.clear();
        s.book.total = 0;
        return (Vec::new(), Vec::new(), only, 0);
    }
    let (picked, total) = s.book.people.pick(&ask);
    s.book.total = total;
    let now = crate::now();
    let words = match &ask {
        Ask::Above(w) | Ask::Only { words: w, .. } => w.clone(),
        Ask::No => Vec::new(),
    };
    let mut rows: Vec<PersonRow> = picked
        .iter()
        .enumerate()
        .map(|(at, &i)| {
            let c = &s.book.people.all[i];
            let mut r = row(&s.book.people, &mut s.apps, &s.words, at, c, &words);
            // Someone who called and was not called back says so, whatever
            // the words found; else one whose message waits.
            if let Some(m) = crate::calls::of(&s.calls, c) {
                r.detail = crate::calls::note(m, now, &s.words).into();
                r.warn = true;
            } else if let Some(u) = crate::texts::of(&s.texts, c) {
                r.detail = crate::texts::note(u, now, &s.words).into();
                r.warn = true;
            }
            r
        })
        .collect();
    // The best lowest, under the thumb, as the files are; a row keeps its
    // place in `shown` by its own `at`.
    rows.reverse();
    s.book.shown = picked;
    if only {
        (Vec::new(), rows, true, total)
    } else {
        (rows, Vec::new(), false, total)
    }
}

pub(crate) fn row(
    people: &People,
    apps: &mut Apps,
    t: &Words,
    at: usize,
    c: &Contact,
    words: &[String],
) -> PersonRow {
    PersonRow {
        at: at as i32,
        name: c.name.as_str().into(),
        initials: people::initials(&c.name).into(),
        detail: people::detail(words, c).into(),
        warn: false,
        badges: model(
            people
                .accounts(c)
                .into_iter()
                .map(|a| badge(people, apps, t, a))
                .collect(),
        ),
    }
}

/// An account as its badge says it: Google's by its address, the phone's
/// and the card's by what they are, an app's by its name — and by its
/// address too when it has one, as a mail app's has.
fn badge(people: &People, apps: &mut Apps, t: &Words, a: &Account) -> Badge {
    let (what, which) = said(people, t, a);
    let (_, mark) = people.label(a);
    let icon = (mark == Mark::App)
        .then(|| apps.icon_of(&people.package(a)))
        .flatten();
    Badge {
        mark: match mark {
            Mark::Google => 0,
            Mark::Phone => 1,
            Mark::Sim => 2,
            Mark::App => 3,
        },
        label: (if which.is_empty() {
            what.clone()
        } else {
            which
        })
        .into(),
        letter: what
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_default()
            .into(),
        iconed: icon.is_some(),
        icon: icon.unwrap_or_default(),
    }
}

/// What an account is and which one: `("Google", "ayse@gmail.com")`,
/// `("Phone", "")`, `("SIM", "SIM1")`, `("WhatsApp", "")`. A number an
/// app's account is named by is the phone's own, and not said.
fn said(people: &People, t: &Words, a: &Account) -> (String, String) {
    let (label, mark) = people.label(a);
    match mark {
        Mark::Google => (label, a.name.clone()),
        Mark::Phone => (t.get("Phone"), String::new()),
        Mark::Sim => (label, a.name.clone()),
        Mark::App if a.name.contains('@') => (label, a.name.clone()),
        Mark::App => (label, String::new()),
    }
}

/// An account as the "+" sheet offers it: what its row says, and what
/// `contact:` is given to list its people — an address, else what it is.
pub(crate) fn choice(people: &People, t: &Words, a: &Account) -> (String, String) {
    let (what, which) = said(people, t, a);
    let (label, mark) = people.label(a);
    let shown = if which.is_empty() {
        what.clone()
    } else {
        format!("{which} · {what}")
    };
    let value = match mark {
        Mark::Phone => t.get("phone"),
        Mark::Sim if !a.name.is_empty() => a.name.clone(),
        Mark::Sim => "sim".to_owned(),
        _ if !a.name.is_empty() && a.name.contains('@') => a.name.clone(),
        _ => label,
    };
    (shown, value)
}

/// The status line under `contact:`: how many.
pub(crate) fn status(s: &State) -> String {
    let total = s.book.total;
    let t = &s.words;
    if !s.settings.contacts {
        return t.get("Searching contacts is off");
    }
    if !s.book.allowed {
        return t.get("Contacts may not be read yet");
    }
    if s.book.people.read.is_none() {
        return t.get("Reading contacts…");
    }
    let shown = s.book.shown.len();
    if shown < total {
        t.with(
            "{shown} of {n} people",
            &[
                ("shown", &t.grouped(shown as u64)),
                ("n", &t.grouped(total as u64)),
            ],
        )
    } else {
        t.with("{n} people", &[("n", &t.grouped(total as u64))])
    }
}

/// Reads the book on a thread when it is searched and may be read, and
/// shows the query again with it.
pub(crate) fn load(w: &Phone) {
    let go = with(|s| {
        let go = s.settings.contacts && s.book.allowed && !s.book.reading;
        s.book.reading |= go;
        go
    });
    if go != Some(true) {
        return;
    }
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let begun = Instant::now();
        let all = scour_device::contacts();
        let kinds = scour_device::authenticators();
        match &all {
            Ok(a) => eprintln!(
                "scour: {} contacts, {} account types, in {} ms",
                a.len(),
                kinds.len(),
                begun.elapsed().as_millis()
            ),
            Err(e) => eprintln!("scour: contacts were not read: {e}"),
        }
        let _ = weak.upgrade_in_event_loop(move |w| {
            with(|s| {
                s.book.reading = false;
                if !s.settings.contacts {
                    return;
                }
                if let Ok(all) = all {
                    s.book.people.all = all;
                }
                s.book.people.kinds = kinds;
                s.book.people.read = Some(Instant::now());
            });
            fill(&w);
            show(&w);
        });
    });
}

/// The book read on this thread: the desktop's drawing of the window, which
/// does not wait for one.
pub(crate) fn load_now(s: &mut State) {
    if s.settings.contacts && s.book.allowed {
        s.book.people.all = scour_device::contacts().unwrap_or_default();
        s.book.people.kinds = scour_device::authenticators();
        s.book.people.read = Some(Instant::now());
    }
}

/// Whether the words may go to the web for suggestions as far as the book
/// is concerned: searched and readable, it is asked (`people::quiet`).
pub(crate) fn quiet(s: &State) -> bool {
    people::quiet(
        s.settings.contacts && s.book.allowed,
        &s.book.people,
        &s.query,
    )
}

/// The permission as Android has it now, against the one last seen: a
/// grant after none turns the search on, wherever it was given — the
/// system's window, or the app's page in the settings, which HyperOS
/// answers by starting the app over. A refusal noted before is forgotten.
/// Whether anything changed, to be saved.
pub(crate) fn seen(settings: &mut Settings, allowed: bool) -> bool {
    if allowed == settings.contacts_granted {
        return false;
    }
    settings.contacts_granted = allowed;
    if allowed {
        settings.contacts = true;
        settings.contacts_refused = false;
    }
    true
}

/// Every `TICK`: whether the permission was given meanwhile — its window
/// is the system's — and the book read again when it is old.
pub(crate) fn ticked(w: &Phone, allowed: bool) {
    let Some((changed, due)) = with(|s| {
        let mut changed = s.book.allowed != allowed;
        s.book.allowed = allowed;
        if seen(&mut s.settings, allowed) {
            s.settings.save(&s.home);
            changed = true;
        }
        if s.settings.contacts && !allowed {
            let again = scour_device::may_ask_contacts_again();
            if again && !s.settings.contacts_refused {
                s.settings.contacts_refused = true;
                s.settings.save(&s.home);
            }
            changed |= again != s.book.may_again;
            s.book.may_again = again;
        }
        let due = s.settings.contacts
            && allowed
            && !s.book.reading
            && s.book.people.read.is_none_or(|t| t.elapsed() > AGAIN);
        (changed, due)
    }) else {
        return;
    };
    if due {
        load(w);
    }
    if changed {
        fill(w);
        show(w);
    }
}

/// The switch, from the settings or the first screen. On, the system is
/// asked — its own window, the person's answer; after a second refusal it
/// shows none, and the app's page in the settings opens instead. Off, the
/// book is dropped from memory.
pub(crate) fn switch(w: &Phone, on: bool) {
    let Some((ask, page, allowed)) = with(|s| {
        s.settings.contacts = on;
        let allowed = scour_device::contacts_allowed();
        s.book.allowed = allowed;
        if !on {
            s.book.people = People::default();
            s.book.shown.clear();
        }
        let ask = on && !allowed;
        let page = ask && s.settings.contacts_refused && !scour_device::may_ask_contacts_again();
        s.settings.save(&s.home);
        (ask, page, allowed)
    }) else {
        return;
    };
    if page {
        let _ = scour_device::app_settings();
    } else if ask {
        let _ = scour_device::ask_contacts();
    } else if on && allowed {
        load(w);
    }
    fill(w);
    show(w);
}

/// The switch's words and state, on the settings page and the first screen.
pub(crate) fn fill(w: &Phone) {
    with(|s| {
        let t = &s.words;
        let (note, warn) = state(s, t);
        let on = s.settings.contacts;
        w.set_contacts_title(t.get("Contacts").into());
        w.set_contacts_lead(
            t.get("People in the address book are found beside the files, by name, number, address or company. Read only: nothing is written, and nothing leaves the phone — not even with suggestions on.")
                .into(),
        );
        w.set_contacts_label(t.get("Search contacts").into());
        w.set_contacts_note(note.as_str().into());
        w.set_contacts_warn(warn);
        w.set_contacts(model(vec![
            Choice {
                label: t.get("On").into(),
                on,
            },
            Choice {
                label: t.get("Off").into(),
                on: !on,
            },
        ]));
        let c = w.global::<Welcome>();
        c.set_contacts_title(t.get("Contacts").into());
        c.set_contacts_body(
            t.get("Scour can find people too, with the account each comes from. Android asks first; nothing is written, and nothing leaves the phone.")
                .into(),
        );
        c.set_contacts_label(t.get("Search contacts").into());
        c.set_contacts_state(if on { note.as_str() } else { "" }.into());
        c.set_contacts_warn(warn);
        c.set_contacts_on(on);
    });
}

/// What the switch's note says, and whether it is a warning.
fn state(s: &State, t: &Words) -> (String, bool) {
    if !s.settings.contacts {
        return (t.get("Off: the address book is not read."), false);
    }
    if !s.book.allowed {
        if !s.settings.contacts_refused {
            return (t.get("Not allowed yet. Tapping On asks."), true);
        }
        if scour_device::may_ask_contacts_again() {
            return (t.get("Not allowed. Tapping On asks once more."), true);
        }
        return (
            t.get("Not allowed. The app's page in the phone's settings gives it: Permissions, Contacts."),
            true,
        );
    }
    match s.book.people.read {
        None => (t.get("Reading contacts…"), false),
        Some(_) => {
            let accounts = s.book.people.every_account().len();
            (
                t.with(
                    "{n} people from {accounts} accounts.",
                    &[
                        ("n", &t.grouped(s.book.people.all.len() as u64)),
                        ("accounts", &t.grouped(accounts as u64)),
                    ],
                ),
                false,
            )
        }
    }
}

/// What a tap on a person's row does.
#[derive(Debug, PartialEq, Eq)]
enum Dial {
    /// The dialler with this number, the call not begun.
    Number(String),
    /// Several numbers and none the default: which one.
    Choose,
    /// No number: the card.
    Card,
}

/// The number a row's tap dials: the one marked the default, else the only
/// one.
fn to_dial(c: &Contact) -> Dial {
    if c.phones.is_empty() {
        return Dial::Card;
    }
    if let Some(n) = c.primary.and_then(|k| c.phones.get(k)) {
        return Dial::Number(n.clone());
    }
    match c.phones.as_slice() {
        [one] => Dial::Number(one.clone()),
        _ => Dial::Choose,
    }
}

/// What a number is, in the reader's words, or its own label.
fn kind_said(k: Option<&NumberKind>, t: &Words) -> String {
    let Some(k) = k else {
        return String::new();
    };
    let msgid = match k.kind {
        0 => return k.label.clone(),
        1 => "Home",
        2 => "Mobile",
        3 => "Work",
        4 | 5 | 13 => "Fax",
        6 => "Pager",
        7 => "Other",
        12 => "Main",
        17 => "Work mobile",
        _ => return String::new(),
    };
    t.get(msgid)
}

/// A person's row tapped: the dialler with their number, the numbers to
/// choose from just above the row, or their card when they have none.
pub(crate) fn tap(w: &Phone, at: usize) {
    let Some(Some(dial)) = with(|s| {
        let &i = s.book.shown.get(at)?;
        Some(to_dial(&s.book.people.all[i]))
    }) else {
        return;
    };
    match dial {
        Dial::Number(n) => run(&Act::Dial(n)),
        Dial::Card => open(w, at),
        Dial::Choose => choose(w, at),
    }
}

fn choose(w: &Phone, at: usize) {
    let Some(Some(ways)) = with(|s| {
        let &i = s.book.shown.get(at)?;
        let c = &s.book.people.all[i];
        let ways: Vec<Way> = c
            .phones
            .iter()
            .enumerate()
            .map(|(k, p)| Way {
                kind: 0,
                value: p.as_str().into(),
                said: kind_said(c.phone_kinds.get(k), &s.words).into(),
            })
            .collect();
        s.book.choices = c.phones.clone();
        Some(ways)
    }) else {
        return;
    };
    w.set_choices(model(ways));
    w.set_choosing(true);
}

/// A number chosen above a row: dialled.
pub(crate) fn chose(w: &Phone, i: usize) {
    let n = with(|s| s.book.choices.get(i).cloned()).flatten();
    close_choice(w);
    if let Some(n) = n {
        run(&Act::Dial(n));
    }
}

/// The numbers above a row put away.
pub(crate) fn close_choice(w: &Phone) {
    w.set_choosing(false);
    with(|s| s.book.choices.clear());
}

/// A person's circle tapped: the card, the whole screen.
pub(crate) fn open(w: &Phone, at: usize) {
    if let Some(Some(i)) = with(|s| s.book.shown.get(at).copied()) {
        open_person(w, i);
    }
}

/// The card of the book's `i`th person.
pub(crate) fn open_person(w: &Phone, i: usize) {
    let shown = with(|s| {
        if i >= s.book.people.all.len() {
            return false;
        }
        s.book.open = Some(i);
        card(w, s, i);
        true
    });
    if shown == Some(true) {
        w.set_page(4);
        w.invoke_focus_keys();
    }
}

fn card(w: &Phone, s: &mut State, i: usize) {
    let t = &s.words;
    let c = s.book.people.all[i].clone();
    let accounts: Vec<AccountLine> = s
        .book
        .people
        .accounts(&c)
        .into_iter()
        .map(|a| {
            let (what, which) = said(&s.book.people, t, a);
            AccountLine {
                badge: badge(&s.book.people, &mut s.apps, t, a),
                what: what.into(),
                which: which.into(),
            }
        })
        .collect();
    let whatsapp = c
        .accounts
        .iter()
        .any(|a| a.kind.starts_with("com.whatsapp"));
    let mut ways = Vec::new();
    let mut lines = Vec::new();
    for (k, p) in c.phones.iter().enumerate() {
        let mut held = vec![
            (
                t.with("Call {number}", &[("number", p)]),
                Act::Dial(p.clone()),
            ),
            (t.get("Send a message"), Act::Sms(p.clone())),
        ];
        if whatsapp {
            held.push((t.get("Write on WhatsApp"), Act::WhatsApp(p.clone())));
        }
        held.push((t.get("Copy the number"), Act::Copy(p.clone())));
        ways.push(Way2 {
            tap: Act::Dial(p.clone()),
            held,
        });
        lines.push(Way {
            kind: 0,
            value: p.as_str().into(),
            said: kind_said(c.phone_kinds.get(k), t).into(),
        });
    }
    for e in &c.emails {
        ways.push(Way2 {
            tap: Act::Mail(e.clone()),
            held: vec![
                (t.get("Write an e-mail"), Act::Mail(e.clone())),
                (t.get("Copy the address"), Act::Copy(e.clone())),
            ],
        });
        lines.push(Way {
            kind: 1,
            value: e.as_str().into(),
            said: "".into(),
        });
    }
    let mut acts = Vec::new();
    let mut buttons = Vec::new();
    if let Some(p) = c.phones.first() {
        acts.push(Act::Dial(p.clone()));
        buttons.push(CardAct {
            label: t.get("Call").into(),
            commands: PHONE.into(),
        });
        acts.push(Act::Sms(p.clone()));
        buttons.push(CardAct {
            label: t.get("Message").into(),
            commands: SMS.into(),
        });
        if whatsapp {
            acts.push(Act::WhatsApp(p.clone()));
            buttons.push(CardAct {
                label: "WhatsApp".into(),
                commands: CHAT.into(),
            });
        }
    }
    if let Some(e) = c.emails.first() {
        acts.push(Act::Mail(e.clone()));
        buttons.push(CardAct {
            label: t.get("E-mail").into(),
            commands: MAIL.into(),
        });
    }
    acts.push(Act::Open(c.id, c.lookup.clone()));
    buttons.push(CardAct {
        label: t.get("Open in contacts").into(),
        commands: BOOK.into(),
    });
    let g = w.global::<Card>();
    g.set_name(c.name.as_str().into());
    g.set_initials(people::initials(&c.name).into());
    g.set_company(c.companies.join(", ").into());
    g.set_accounts_title(t.get("Accounts").into());
    g.set_accounts(model(accounts));
    g.set_ways_title(t.get("Numbers and addresses").into());
    g.set_ways(model(lines));
    g.set_acts(model(buttons));
    s.book.acts = acts;
    s.book.ways = ways;
}

/// A person held: what can be done, as a found file's menu is offered.
pub(crate) fn held(w: &Phone, at: usize) {
    let Some(Some((name, items))) = with(|s| {
        let &i = s.book.shown.get(at)?;
        let c = &s.book.people.all[i];
        let t = &s.words;
        let whatsapp = c
            .accounts
            .iter()
            .any(|a| a.kind.starts_with("com.whatsapp"));
        let mut items = Vec::new();
        if let Some(p) = c.phones.first() {
            items.push((
                t.with("Call {number}", &[("number", p)]),
                Act::Dial(p.clone()),
            ));
            items.push((t.get("Send a message"), Act::Sms(p.clone())));
            if whatsapp {
                items.push((t.get("Write on WhatsApp"), Act::WhatsApp(p.clone())));
            }
        }
        if let Some(e) = c.emails.first() {
            items.push((t.get("Write an e-mail"), Act::Mail(e.clone())));
        }
        items.push((t.get("Open in contacts"), Act::Open(c.id, c.lookup.clone())));
        if let Some(p) = c.phones.first() {
            items.push((t.get("Copy the number"), Act::Copy(p.clone())));
        }
        items.push((t.get("Copy the name"), Act::Copy(c.name.clone())));
        Some((c.name.clone(), items))
    }) else {
        return;
    };
    open_sheet(
        w,
        name,
        items
            .into_iter()
            .map(|(l, a)| (l, Sheet::Person(a)))
            .collect(),
    );
}

/// What a button, a line or a menu item does.
pub(crate) fn run(act: &Act) {
    let r = match act {
        Act::Dial(n) => scour_device::dial(n),
        Act::Sms(n) => scour_device::send_to(&format!("smsto:{}", dialled(n))),
        // WhatsApp's own answer to a number: the chat, never a web page.
        Act::WhatsApp(n) => {
            scour_device::send_to_in(&format!("smsto:{}", dialled(n)), "com.whatsapp")
        }
        Act::Mail(e) => scour_device::send_to(&format!("mailto:{e}")),
        Act::Open(id, lookup) => scour_device::open_contact(*id, lookup),
        Act::Copy(text) => scour_device::copy(text),
        Act::Calls => scour_device::open_calls(),
        Act::Texts => scour_device::open_texts(),
    };
    if let Err(e) = r {
        // The kind alone: the number or the address is not the log's.
        eprintln!("scour: {} did not start: {e}", act.kind());
    }
}

/// A number as an address takes it: digits and a leading `+`.
pub(crate) fn dialled(n: &str) -> String {
    let mut out = String::new();
    for c in n.chars() {
        if c.is_ascii_digit() || (c == '+' && out.is_empty()) {
            out.push(c);
        }
    }
    out
}

/// The card's back, its buttons and its lines.
pub(crate) fn wire(w: &Phone) {
    let c = w.global::<Card>();
    let weak = w.as_weak();
    c.on_back(move || {
        if let Some(w) = weak.upgrade() {
            close(&w);
        }
    });
    c.on_act(|i| {
        if let Some(Some(a)) = with(|s| s.book.acts.get(i as usize).cloned()) {
            run(&a);
        }
    });
    c.on_way(|i| {
        if let Some(Some(a)) = with(|s| s.book.ways.get(i as usize).map(|w| w.tap.clone())) {
            run(&a);
        }
    });
    let weak = w.as_weak();
    c.on_way_held(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(Some((title, items))) = with(|s| {
            let way = s.book.ways.get(i as usize)?;
            let title = match &way.tap {
                Act::Dial(v) | Act::Mail(v) => v.clone(),
                _ => String::new(),
            };
            Some((title, way.held.clone()))
        }) else {
            return;
        };
        open_sheet(
            &w,
            title,
            items
                .into_iter()
                .map(|(l, a)| (l, Sheet::Person(a)))
                .collect(),
        );
    });
}

pub(crate) fn close(w: &Phone) {
    with(|s| s.book.open = None);
    w.set_page(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_tap_dials_the_default_or_the_only_number() {
        let person = |phones: &[&str], primary: Option<usize>| Contact {
            phones: phones.iter().map(|p| (*p).to_owned()).collect(),
            primary,
            ..Contact::default()
        };
        assert_eq!(to_dial(&person(&[], None)), Dial::Card);
        assert_eq!(
            to_dial(&person(&["0532"], None)),
            Dial::Number("0532".into())
        );
        assert_eq!(to_dial(&person(&["0532", "0212"], None)), Dial::Choose);
        assert_eq!(
            to_dial(&person(&["0532", "0212"], Some(1))),
            Dial::Number("0212".into())
        );
        // A default the list no longer holds is no default.
        assert_eq!(to_dial(&person(&["0532", "0212"], Some(5))), Dial::Choose);
        let t = Words::new("tr");
        let kind = |kind: u32, label: &str| NumberKind {
            kind,
            label: label.into(),
        };
        assert_eq!(kind_said(Some(&kind(2, "")), &t), "Cep");
        assert_eq!(kind_said(Some(&kind(0, "Yazlık")), &t), "Yazlık");
        assert_eq!(kind_said(None, &t), "");
    }

    #[test]
    fn a_number_is_dialled_as_digits() {
        assert_eq!(dialled("+90 (532) 111-22-33"), "+905321112233");
        assert_eq!(dialled("0532 111 22 33"), "05321112233");
        assert_eq!(dialled("12+34"), "1234");
    }

    /// Given in the system's settings with the switch left off — the
    /// owner's phone, 5 December — the search is on; "Off" chosen while
    /// granted stays off; taken away and given again, on again.
    #[test]
    fn a_grant_seen_turns_the_search_on_once() {
        let mut s = Settings::default();
        assert!(!seen(&mut s, false));
        assert!(!s.contacts);
        assert!(seen(&mut s, true));
        assert!(s.contacts && s.contacts_granted);
        s.contacts = false;
        assert!(!seen(&mut s, true));
        assert!(!s.contacts);
        assert!(seen(&mut s, false));
        assert!(!s.contacts);
        s.contacts_refused = true;
        assert!(seen(&mut s, true));
        assert!(s.contacts && !s.contacts_refused);
    }
}
