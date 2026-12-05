//! The address book in the search: who a query names, the few above the
//! applications, `contact:` alone, and each person's accounts said plainly.
//! Read from the system and kept in memory; nothing of it is written or
//! leaves the phone. A query that names someone, or might while the book
//! is still being read, is never offered to the web ([`quiet`]).

use scour_core::text::{DefaultFolder, Unaccented};
use scour_device::{Account, Authenticator, Contact};
use std::borrow::Cow;
use std::time::Instant;

/// How many stand above the applications on a query of plain words.
pub(crate) const ABOVE: usize = 3;
/// How many `contact:` lists; the status line says when there are more.
pub(crate) const ONLY: usize = 200;

/// The field that lists people alone, as it may be spelled; a value after
/// it names an account.
const SPELLINGS: &[&str] = &[
    "contact", "contacts", "people", "kisi", "kişi", "kisiler", "kişiler", "rehber",
];

/// What a query asks of the address book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A question about files: a filter, a path, a pattern.
    No,
    /// Plain words: the few they name, above the applications.
    Above(Vec<String>),
    /// `contact:` — people alone, of one account when it names one.
    Only {
        account: Option<String>,
        words: Vec<String>,
    },
}

/// What `query` asks. Two letters at least before plain words name anyone:
/// one names half the book.
pub(crate) fn ask(query: &str) -> Ask {
    let mut words = Vec::new();
    let mut only = None;
    let mut other = false;
    for t in scour_ui::lens::terms(query) {
        let raw = &query[t.start..t.end];
        if let Some(account) = field(raw) {
            only = Some(account);
            continue;
        }
        let plain = t.field.is_none()
            && !t.not
            && !raw.contains([':', '*', '?', '/', '\\', '|', '(', ')', '<', '>']);
        let value = t.value.trim();
        if plain && !value.is_empty() {
            words.extend(value.split_whitespace().map(DefaultFolder::of));
        } else if !value.is_empty() || t.field.is_some() {
            other = true;
        }
    }
    if let Some(account) = only {
        return Ask::Only { account, words };
    }
    other |= query.contains('|');
    if other || words.iter().map(|w| w.chars().count()).sum::<usize>() < 2 {
        return Ask::No;
    }
    Ask::Above(words)
}

/// `contact:` and its spellings: `Some(None)` alone, `Some(Some(account))`
/// with a value. Not one negated: `!contact:` asks nothing of people.
fn field(raw: &str) -> Option<Option<String>> {
    let (name, value) = raw.split_once(':')?;
    if !SPELLINGS.contains(&DefaultFolder::of(name).as_str()) {
        return None;
    }
    let value = value.trim().trim_matches('"').trim();
    Some((!value.is_empty()).then(|| DefaultFolder::of(value)))
}

/// `query` listing people alone, of the account `value` names when one
/// does: a `contact:` term already there gives way, the words stay. The
/// field is written as the reader's language spells it, `spelled`.
pub(crate) fn listing(query: &str, spelled: &str, value: Option<&str>) -> String {
    let mut rest = String::new();
    for t in scour_ui::lens::terms(query) {
        let raw = &query[t.start..t.end];
        if field(raw).is_none() {
            rest.push(' ');
            rest.push_str(raw);
        }
    }
    let value = value.map_or(String::new(), |v| {
        if v.contains(char::is_whitespace) {
            format!("\"{v}\"")
        } else {
            v.to_owned()
        }
    });
    format!("{spelled}{value}{rest} ")
}

/// The account a `contact:` in `query` names, folded; `Some(None)` for all.
pub(crate) fn listed(query: &str) -> Option<Option<String>> {
    match ask(query) {
        Ask::Only { account, .. } => Some(account),
        _ => None,
    }
}

/// Whether `query` is `contact:`, which no file search answers.
pub(crate) fn only(query: &str) -> bool {
    matches!(ask(query), Ask::Only { .. })
}

/// The address book as read, and what the system calls its accounts.
#[derive(Default)]
pub(crate) struct People {
    pub all: Vec<Contact>,
    pub kinds: Vec<Authenticator>,
    /// When it was read; none yet while the first reading runs.
    pub read: Option<Instant>,
}

impl People {
    /// The indices of those `ask` names, best first, and how many there
    /// were before `ONLY` cut them.
    pub fn pick(&self, ask: &Ask) -> (Vec<usize>, usize) {
        match ask {
            Ask::No => (Vec::new(), 0),
            Ask::Above(words) => {
                let mut scored: Vec<(u32, usize)> = self
                    .all
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| fit(words, c).map(|f| (f, i)))
                    .collect();
                self.sort(&mut scored);
                let n = scored.len();
                (scored.into_iter().take(ABOVE).map(|(_, i)| i).collect(), n)
            }
            Ask::Only { account, words } => {
                let mut scored: Vec<(u32, usize)> = self
                    .all
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        account
                            .as_deref()
                            .is_none_or(|a| c.accounts.iter().any(|x| self.of(x, a)))
                    })
                    .filter_map(|(i, c)| {
                        if words.is_empty() {
                            Some((0, i))
                        } else {
                            fit(words, c).map(|f| (f, i))
                        }
                    })
                    .collect();
                self.sort(&mut scored);
                let n = scored.len();
                (scored.into_iter().take(ONLY).map(|(_, i)| i).collect(), n)
            }
        }
    }

    /// The fit first, then the starred, then the name as a person reads it.
    fn sort(&self, scored: &mut [(u32, usize)]) {
        scored.sort_by(|a, b| {
            let (x, y) = (&self.all[a.1], &self.all[b.1]);
            b.0.cmp(&a.0)
                .then(y.starred.cmp(&x.starred))
                .then_with(|| Unaccented::of(&x.name).cmp(&Unaccented::of(&y.name)))
        });
    }

    /// Whether `account` is the one a `contact:` value names: its address
    /// or number, or what it is — `google`, `whatsapp`, `phone`, `sim`.
    fn of(&self, account: &Account, value: &str) -> bool {
        let value = Unaccented::of(value);
        let named = |s: &str| Unaccented::of(s) == value;
        let (label, mark) = self.label(account);
        let what = match mark {
            Mark::Phone => &["phone", "telefon", "device", "cihaz"][..],
            Mark::Sim => &["sim"][..],
            Mark::Google => &["google"][..],
            Mark::App => &[][..],
        };
        what.contains(&value.as_str())
            || named(&account.name)
            || named(&account.kind)
            || named(&label)
            || self
                .kinds
                .iter()
                .any(|k| k.kind == account.kind && named(&k.label))
    }

    /// What an account is called, and the mark it is drawn with.
    pub fn label(&self, account: &Account) -> (String, Mark) {
        let kind = account.kind.as_str();
        let lower = kind.to_ascii_lowercase();
        if kind == "com.google" {
            return ("Google".to_owned(), Mark::Google);
        }
        if LOCAL.contains(&kind) {
            return ("phone".to_owned(), Mark::Phone);
        }
        if lower.contains("sim") || lower.contains("icc") {
            return ("SIM".to_owned(), Mark::Sim);
        }
        if let Some((_, name)) = KNOWN.iter().find(|(k, _)| lower.starts_with(k)) {
            return ((*name).to_owned(), Mark::App);
        }
        if let Some(a) = self.kinds.iter().find(|a| a.kind == kind) {
            return (a.label.clone(), Mark::App);
        }
        (kind.to_owned(), Mark::App)
    }

    /// The package whose icon an account is drawn with: the app that adds
    /// such accounts, as the system says, else its type when it is one.
    pub fn package(&self, account: &Account) -> String {
        self.kinds
            .iter()
            .find(|a| a.kind == account.kind)
            .map_or_else(|| account.kind.clone(), |a| a.package.clone())
    }

    /// A person's accounts in the order shown: Google first, then apps,
    /// then the phone and its card.
    pub fn accounts<'a>(&self, c: &'a Contact) -> Vec<&'a Account> {
        let mut out: Vec<&Account> = c.accounts.iter().collect();
        out.sort_by_key(|a| {
            let rank = match self.label(a).1 {
                Mark::Google => 0,
                Mark::App => 1,
                Mark::Phone => 2,
                Mark::Sim => 3,
            };
            (rank, a.name.clone())
        });
        out
    }

    /// Every account any person comes from, with how many come from it.
    pub fn every_account(&self) -> Vec<(Account, usize)> {
        let mut out: Vec<(Account, usize)> = Vec::new();
        for c in &self.all {
            for a in &c.accounts {
                match out.iter_mut().find(|(x, _)| x == a) {
                    Some((_, n)) => *n += 1,
                    None => out.push((a.clone(), 1)),
                }
            }
        }
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

/// How an account is drawn beside a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Google,
    Phone,
    Sim,
    /// The app that adds it: its icon, else its first letter.
    App,
}

/// Types the phone itself keeps contacts under, as makers name them; empty
/// is the stock one.
const LOCAL: &[&str] = &[
    "",
    "com.android.localphone",
    "com.android.contacts.default",
    "vnd.sec.contact.phone",
    "com.xiaomi.contacts.local",
    "com.oppo.contacts.device",
    "com.coloros.contacts.device",
    "com.huawei.contacts.local",
    "com.oneplus.contacts.local",
    "local",
    "phone",
];

/// Account types named here when the system does not name them — an app
/// the package rules hide from Scour still says what it is.
const KNOWN: &[(&str, &str)] = &[
    ("com.whatsapp.w4b", "WhatsApp Business"),
    ("com.whatsapp", "WhatsApp"),
    ("org.telegram", "Telegram"),
    ("com.viber", "Viber"),
    ("org.thoughtcrime.securesms", "Signal"),
    ("com.skype", "Skype"),
    ("com.microsoft.office.outlook", "Outlook"),
    ("com.microsoft.exchange", "Exchange"),
    ("com.google.android.gm.exchange", "Exchange"),
    ("com.android.exchange", "Exchange"),
    ("com.linkedin", "LinkedIn"),
    ("com.facebook", "Facebook"),
    ("com.xiaomi", "Xiaomi"),
    ("com.huawei", "Huawei"),
    ("com.osp.app.signin", "Samsung"),
    ("com.samsung", "Samsung"),
];

/// How well `words` name `c`, higher better; `None` when one does not.
/// Each word on its own, the weakest decides: the start of the name, of
/// one of its words, its initials, a number holding the digits, a company,
/// an address, and inside the name.
pub(crate) fn fit(words: &[String], c: &Contact) -> Option<u32> {
    let mut least = u32::MAX;
    for w in words {
        least = least.min(one(w, c)?);
    }
    (least != u32::MAX).then_some(least)
}

fn one(w: &str, c: &Contact) -> Option<u32> {
    // A word with no mark finds names with or without one — `sukru` is
    // `Şükrü` — and one with a mark finds that spelling, as file names do.
    let bare = matches!(Unaccented::of_folded(w), Cow::Borrowed(_));
    let fold = |s: &str| {
        if bare {
            Unaccented::of(s)
        } else {
            DefaultFolder::of(s)
        }
    };
    let long = w.chars().count() >= 3;
    let name = fold(&c.name);
    let parts = pieces(&name);
    let initials: String = parts.iter().filter_map(|p| p.chars().next()).collect();
    if name.starts_with(w) {
        return Some(100);
    }
    if parts.iter().any(|p| p.starts_with(w)) {
        return Some(80);
    }
    if w.chars().count() >= 2 && initials.starts_with(w) {
        return Some(70);
    }
    if number_holds(w, c) {
        return Some(60);
    }
    if c.companies
        .iter()
        .any(|co| pieces(&fold(co)).iter().any(|p| p.starts_with(w)))
    {
        return Some(50);
    }
    if long && c.emails.iter().any(|e| fold(e).contains(w)) {
        return Some(40);
    }
    if long && name.contains(w) {
        return Some(30);
    }
    None
}

/// A word of three digits or more, spaces and signs aside, that one of
/// the numbers holds: `0532` and `+90 532` are one number.
fn number_holds(w: &str, c: &Contact) -> bool {
    let want = digits(w);
    if want.len() < 3 || want.len() * 2 < w.chars().filter(|c| !c.is_whitespace()).count() {
        return false;
    }
    let want = want.trim_start_matches('0');
    !want.is_empty() && c.phones.iter().any(|p| digits(p).contains(want))
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// A folded name's words: cut at anything not a letter or digit.
fn pieces(name: &str) -> Vec<&str> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect()
}

/// The two letters on a person's circle: the first of the first and of the
/// last word, Turkish capitals.
pub(crate) fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |w: &&str| w.chars().next();
    let letters: String = match (words.first(), words.last()) {
        (Some(a), Some(b)) if words.len() > 1 => first(a).into_iter().chain(first(b)).collect(),
        (Some(a), _) => first(a).into_iter().collect(),
        _ => String::new(),
    };
    scour_core::text::upper_tr(&letters)
}

/// What the second place on a person's row says: the number, address or
/// company a word found that the name did not, else the first number, else
/// the first address.
pub(crate) fn detail(words: &[String], c: &Contact) -> String {
    for w in words {
        if one(w, c).is_some_and(|f| f >= 70 || f == 30) {
            continue;
        }
        if number_holds(w, c) {
            let want = digits(w);
            let want = want.trim_start_matches('0');
            if let Some(p) = c.phones.iter().find(|p| digits(p).contains(want)) {
                return p.clone();
            }
        }
        let bare = matches!(Unaccented::of_folded(w), Cow::Borrowed(_));
        let fold = |s: &str| {
            if bare {
                Unaccented::of(s)
            } else {
                DefaultFolder::of(s)
            }
        };
        if let Some(e) = c.emails.iter().find(|e| fold(e).contains(w.as_str())) {
            return e.clone();
        }
        if let Some(co) = c
            .companies
            .iter()
            .find(|co| pieces(&fold(co)).iter().any(|p| p.starts_with(w.as_str())))
        {
            return co.clone();
        }
    }
    c.phones
        .first()
        .or(c.emails.first())
        .or(c.companies.first())
        .cloned()
        .unwrap_or_default()
}

/// Whether the words typed are kept off the web: a query for people alone
/// always; with contacts searched, one with a word that names anyone in
/// the book — the whole query need not, `hava sule` holds a name — and any
/// while the book is not read yet, so whether it does is not known. Every
/// suggestion asked passes here first (`ask_suggestions`).
pub(crate) fn quiet(on: bool, people: &People, query: &str) -> bool {
    if matches!(ask(query), Ask::Only { .. }) {
        return true;
    }
    if !on {
        return false;
    }
    let words = loose(query);
    if people.read.is_none() {
        return !words.is_empty();
    }
    words
        .iter()
        .filter(|w| w.chars().count() >= 2)
        .any(|w| people.all.iter().any(|c| one(w, c).is_some()))
}

/// Every word of `query`, folded, a filter's value and its name among
/// them: for keeping off the web, not for searching.
fn loose(query: &str) -> Vec<String> {
    query
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ':' | '"'
                        | '('
                        | ')'
                        | '|'
                        | '!'
                        | '*'
                        | '?'
                        | '/'
                        | '\\'
                        | '<'
                        | '>'
                        | ','
                        | ';'
                )
        })
        .filter(|w| !w.is_empty())
        .map(DefaultFolder::of)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, phones: &[&str], emails: &[&str], companies: &[&str]) -> Contact {
        Contact {
            name: name.to_owned(),
            phones: phones.iter().map(|s| (*s).to_owned()).collect(),
            emails: emails.iter().map(|s| (*s).to_owned()).collect(),
            companies: companies.iter().map(|s| (*s).to_owned()).collect(),
            ..Contact::default()
        }
    }

    fn book() -> People {
        let google = |a: &str| Account {
            kind: "com.google".into(),
            name: a.into(),
        };
        let mut sukru = person(
            "Şükrü Yılmaz",
            &["+90 532 111 22 33"],
            &["sukru@ornek.com.tr"],
            &["Yılmaz Hukuk"],
        );
        sukru.accounts = vec![
            Account {
                kind: "com.whatsapp".into(),
                name: "WhatsApp".into(),
            },
            google("ayse.deneme@gmail.com"),
        ];
        let mut ayse = person("Ayşe Demir", &["0533 444 55 66"], &["ayse@is.com"], &[]);
        ayse.accounts = vec![google("is.hesabi@gmail.com")];
        let mut cagla = person("Çağla Öztürk", &["0212 555 00 11"], &[], &["Öztürk İnşaat"]);
        cagla.accounts = vec![Account::default()];
        People {
            all: vec![sukru, ayse, cagla],
            kinds: Vec::new(),
            read: Some(Instant::now()),
        }
    }

    fn words(q: &str) -> Vec<String> {
        match ask(q) {
            Ask::Above(w) | Ask::Only { words: w, .. } => w,
            Ask::No => Vec::new(),
        }
    }

    #[test]
    fn a_word_without_marks_finds_the_name_with_them() {
        let b = book();
        let (found, _) = b.pick(&ask("sukru"));
        assert_eq!(found, vec![0]);
        let (found, _) = b.pick(&ask("cagla oz"));
        assert_eq!(found, vec![2]);
        // A mark typed is a mark wanted.
        assert!(b.pick(&ask("şukru")).0.is_empty());
        assert_eq!(b.pick(&ask("ŞÜKRÜ")).0, vec![0]);
        // The dotted and dotless i are one letter.
        assert_eq!(b.pick(&ask("YILMAZ")).0, vec![0]);
    }

    #[test]
    fn numbers_addresses_and_companies_find_a_person() {
        let b = book();
        assert_eq!(b.pick(&ask("0532 111")).0, vec![0]);
        assert_eq!(b.pick(&ask("5324")).0, Vec::<usize>::new());
        assert_eq!(b.pick(&ask("44455")).0, vec![1]);
        assert_eq!(b.pick(&ask("insaat")).0, vec![2]);
        assert_eq!(b.pick(&ask("ornek")).0, vec![0]);
        assert_eq!(detail(&words("0532"), &b.all[0]), "+90 532 111 22 33");
        assert_eq!(detail(&words("insaat"), &b.all[2]), "Öztürk İnşaat");
        // A word the name holds says nothing of the rest: the number.
        assert_eq!(detail(&words("ayse"), &b.all[1]), "0533 444 55 66");
        assert_eq!(detail(&words("su"), &b.all[0]), "+90 532 111 22 33");
        assert_eq!(detail(&words("ornek"), &b.all[0]), "sukru@ornek.com.tr");
    }

    #[test]
    fn one_letter_or_a_filter_names_no_one() {
        assert_eq!(ask("s"), Ask::No);
        assert_eq!(ask("kind:image sukru"), Ask::No);
        assert_eq!(ask("*.pdf"), Ask::No);
        assert_eq!(ask("su"), Ask::Above(vec!["su".into()]));
    }

    #[test]
    fn contact_lists_people_alone_and_an_account_narrows_them() {
        let b = book();
        assert!(only("kişi:"));
        assert!(only("contact: sukru"));
        assert!(!only("!contact:"));
        assert_eq!(b.pick(&ask("kişi:")).0.len(), 3);
        assert_eq!(b.pick(&ask("kisi:is.hesabi@gmail.com")).0, vec![1]);
        assert_eq!(b.pick(&ask("rehber:google")).0, vec![1, 0]);
        assert_eq!(b.pick(&ask("contact:whatsapp")).0, vec![0]);
        assert_eq!(b.pick(&ask("contact:phone")).0, vec![2]);
        assert_eq!(b.pick(&ask("kişi:telefon")).0, vec![2]);
        assert_eq!(b.pick(&ask("kişi:google ayse")).0, vec![1]);
    }

    #[test]
    fn a_listing_keeps_the_words_and_takes_one_account() {
        assert_eq!(listing("sukru", "kişi:", None), "kişi: sukru ");
        assert_eq!(
            listing("kişi:telefon sukru", "kişi:", Some("a@gmail.com")),
            "kişi:a@gmail.com sukru "
        );
        assert_eq!(
            listing("", "contact:", Some("WhatsApp Business")),
            "contact:\"WhatsApp Business\" "
        );
        assert_eq!(
            listed("contact:\"WhatsApp Business\" ali"),
            Some(Some("whatsapp business".into()))
        );
        assert_eq!(listed("kişi: ali"), Some(None));
        assert_eq!(listed("ali"), None);
    }

    #[test]
    fn accounts_are_named_and_google_comes_first() {
        let b = book();
        let shown: Vec<String> = b.accounts(&b.all[0]).iter().map(|a| b.label(a).0).collect();
        assert_eq!(shown, vec!["Google", "WhatsApp"]);
        assert_eq!(
            b.label(&Account::default()),
            ("phone".to_owned(), Mark::Phone)
        );
        let sim = Account {
            kind: "vnd.sec.contact.sim".into(),
            name: "SIM1".into(),
        };
        assert_eq!(b.label(&sim).1, Mark::Sim);
        assert_eq!(initials("Şükrü Yılmaz"), "ŞY");
        assert_eq!(initials("ismail"), "İ");
    }

    /// The guarantee: with contacts searched, a query naming someone, one
    /// listing people, and any while the book is unread are kept off the
    /// web; a query naming no one is the web's as before.
    #[test]
    fn a_query_naming_a_person_never_goes_to_the_web() {
        let b = book();
        assert!(quiet(true, &b, "sukru"));
        assert!(quiet(true, &b, "0532"));
        assert!(quiet(true, &b, "ayse@is"));
        assert!(quiet(true, &b, "kişi:"));
        assert!(quiet(true, &b, "contact: hava durumu"));
        assert!(!quiet(true, &b, "hava durumu"));
        assert!(!quiet(true, &b, "kind:image"));
        // One word naming someone is enough, wherever it stands.
        assert!(quiet(true, &b, "hava sukru"));
        assert!(quiet(true, &b, "sukru avukat"));
        assert!(quiet(true, &b, "kind:image ayşe"));
        assert!(quiet(true, &b, "fatura 0533"));
        assert!(quiet(true, &b, "öztürk inşaat adresi"));
        let unread = People::default();
        assert!(quiet(true, &unread, "hava durumu"));
        // Off, the book is not searched and says nothing of the query; a
        // query for people alone stays on the phone even then.
        assert!(!quiet(false, &b, "sukru"));
        assert!(quiet(false, &b, "kişi: sukru"));
        assert!(quiet(false, &unread, "rehber:"));
    }

    /// The guard stands in the way: the app's one fetch is the
    /// suggestions', asked only past `quiet`, and the rows a tap would send
    /// out are dropped by it, those that stay on the phone kept.
    #[test]
    fn the_web_is_reached_only_past_the_guard() {
        let code = include_str!("lib.rs");
        assert_eq!(
            code.matches("scour_device::fetch(").count(),
            1,
            "one way to the web"
        );
        let ask = &code[code.find("fn ask_suggestions").expect("ask_suggestions")..];
        let guard = ask.find("book::quiet(s)").expect("suggestions ask quiet");
        assert!(guard < ask.find("scour_device::fetch(").unwrap());
        let rows = &code[code.find("if book::quiet(s) {").expect("rows ask quiet")..];
        assert!(rows[..120].contains("retain(|r| !r.does.outward())"));
        use crate::web::Does;
        assert!(Does::Search(String::new()).outward());
        assert!(Does::Open(String::new()).outward());
        for stays in [
            Does::Copy(String::new()),
            Does::Timer(60),
            Does::Dial(String::new()),
            Does::Settings(""),
        ] {
            assert!(!stays.outward());
        }
    }

    /// Read only, held by the code: every Java name the address book's
    /// reader calls is one of these, none of them writes, and the manifest
    /// asks to read and not to write. A new call fails here until it is
    /// looked at and added.
    #[test]
    fn the_address_book_is_only_read() {
        const READS: &[&str] = &[
            "android/accounts/AccountManager",
            "android/net/Uri",
            "checkSelfPermission",
            "close",
            "get",
            "getAuthenticatorTypes",
            "getClass",
            "getContentResolver",
            "getLong",
            "getName",
            "getPackageManager",
            "getPackageName",
            "getString",
            "getText",
            "labelId",
            "moveToNext",
            "packageName",
            "parse",
            "query",
            "requestPermissions",
            "setPackage",
            "shouldShowRequestPermissionRationale",
            "type",
        ];
        const WRITES: &[&str] = &[
            "insert",
            "bulkInsert",
            "update",
            "delete",
            "applyBatch",
            "call",
            "openOutputStream",
            "openFileDescriptor",
            "openAssetFileDescriptor",
            "addAccountExplicitly",
            "removeAccount",
            "setUserData",
        ];
        let code = include_str!("../../../crates/scour-device/src/android/contacts.rs");
        let called: Vec<&str> = code
            .split("jni_str!(\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(called.contains(&"query"), "the reader was not found");
        for name in called {
            assert!(
                READS.contains(&name),
                "a new Java call in the reader: {name}"
            );
            assert!(!WRITES.contains(&name), "{name} writes");
        }
        let manifest = include_str!("../android/AndroidManifest.xml");
        assert!(manifest.contains("android.permission.READ_CONTACTS"));
        assert!(!manifest.contains("WRITE_CONTACTS"));
    }
}
