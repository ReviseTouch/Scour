//! Answers the query gives on the phone alone, without the network: a timer
//! to set, a number to dial, a page of the system's settings. Each is a row
//! above the applications, beside the sum and the address `web.rs` gives;
//! nothing here starts anything, `lib.rs` does on a tap.

/// What a row does when tapped.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Answer {
    /// A timer of this many seconds, handed to the clock.
    Timer(u32),
    /// The dialler with this number in it.
    Number(String),
    /// A page of the system's settings.
    Settings(&'static Page),
}

/// A page of the system's settings, found by the words it goes by.
#[derive(Debug, PartialEq)]
pub(crate) struct Page {
    pub action: &'static str,
    /// Its name, a msgid.
    pub name: &'static str,
    /// The words it is found by, in Turkish and English, folded.
    pub words: &'static [&'static str],
}

/// The pages offered, by the words a person would type for them.
pub(crate) const PAGES: &[Page] = &[
    Page {
        action: "android.settings.WIFI_SETTINGS",
        name: "Wi-Fi",
        words: &["wifi", "wi-fi", "kablosuz", "wireless", "internet"],
    },
    Page {
        action: "android.settings.BLUETOOTH_SETTINGS",
        name: "Bluetooth",
        words: &["bluetooth"],
    },
    Page {
        action: "android.intent.action.POWER_USAGE_SUMMARY",
        name: "Battery",
        words: &["pil", "batarya", "sarj", "battery"],
    },
    Page {
        action: "android.settings.DISPLAY_SETTINGS",
        name: "Display",
        words: &["ekran", "parlaklik", "display", "brightness"],
    },
    Page {
        action: "android.settings.INTERNAL_STORAGE_SETTINGS",
        name: "Storage",
        words: &["depolama", "bellek", "storage"],
    },
    Page {
        action: "android.settings.APPLICATION_DEVELOPMENT_SETTINGS",
        name: "Developer options",
        words: &["gelistirici", "developer"],
    },
    Page {
        action: "android.settings.AIRPLANE_MODE_SETTINGS",
        name: "Airplane mode",
        words: &["ucak modu", "ucak", "airplane", "flight"],
    },
    Page {
        action: "android.settings.SOUND_SETTINGS",
        name: "Sound",
        words: &["ses", "zil", "sound", "ringtone", "volume"],
    },
    Page {
        action: "android.settings.ACCESSIBILITY_SETTINGS",
        name: "Accessibility",
        words: &["erisilebilirlik", "accessibility"],
    },
    Page {
        action: "android.settings.APPLICATION_SETTINGS",
        name: "Apps settings",
        words: &["uygulamalar", "uygulama ayarlari", "apps", "applications"],
    },
    Page {
        action: "android.settings.LOCATION_SOURCE_SETTINGS",
        name: "Location",
        words: &["konum", "gps", "location"],
    },
    Page {
        action: "android.settings.WIRELESS_SETTINGS",
        name: "Network",
        words: &["ag", "mobil veri", "network", "mobile data"],
    },
    Page {
        action: "android.settings.LOCALE_SETTINGS",
        name: "Language",
        words: &["dil", "language"],
    },
    Page {
        action: "android.settings.DATE_SETTINGS",
        name: "Date and time",
        words: &["tarih", "saat ayari", "date", "time"],
    },
    Page {
        action: "android.settings.SECURITY_SETTINGS",
        name: "Security",
        words: &["guvenlik", "kilit", "security", "lock"],
    },
    Page {
        action: "android.settings.PRIVACY_SETTINGS",
        name: "Privacy",
        words: &["gizlilik", "privacy"],
    },
    Page {
        action: "android.settings.NFC_SETTINGS",
        name: "NFC",
        words: &["nfc"],
    },
    Page {
        action: "android.settings.VPN_SETTINGS",
        name: "VPN",
        words: &["vpn"],
    },
    Page {
        action: "android.settings.MANAGE_DEFAULT_APPS_SETTINGS",
        name: "Default apps",
        words: &["varsayilan", "default apps"],
    },
    Page {
        action: "android.settings.HOME_SETTINGS",
        name: "Home app",
        words: &["ana ekran", "home", "launcher"],
    },
    Page {
        action: "android.settings.DEVICE_INFO_SETTINGS",
        name: "About phone",
        words: &["telefon hakkinda", "about phone", "about"],
    },
    Page {
        action: "android.settings.NOTIFICATION_SETTINGS",
        name: "Notifications",
        words: &["bildirimler", "bildirim", "notifications"],
    },
    Page {
        action: "android.settings.TETHER_SETTINGS",
        name: "Hotspot",
        words: &[
            "erisim noktasi",
            "hotspot",
            "internet paylasimi",
            "tethering",
        ],
    },
    Page {
        action: "android.settings.DATA_USAGE_SETTINGS",
        name: "Data usage",
        words: &["veri kullanimi", "kota", "data usage"],
    },
    Page {
        action: "android.settings.BATTERY_SAVER_SETTINGS",
        name: "Battery saver",
        words: &["pil tasarrufu", "tasarruf", "battery saver"],
    },
    Page {
        action: "android.settings.ZEN_MODE_PRIORITY_SETTINGS",
        name: "Do not disturb",
        words: &["rahatsiz etmeyin", "sessiz mod", "do not disturb", "dnd"],
    },
    Page {
        action: "android.settings.INPUT_METHOD_SETTINGS",
        name: "Keyboard",
        words: &["klavye", "giris yontemi", "keyboard"],
    },
    Page {
        action: "android.settings.SYNC_SETTINGS",
        name: "Accounts and sync",
        words: &["hesaplar", "senkronizasyon", "accounts", "sync"],
    },
    Page {
        action: "android.settings.CAST_SETTINGS",
        name: "Cast",
        words: &["yansitma", "ekran yansitma", "cast"],
    },
    Page {
        action: "android.settings.NIGHT_DISPLAY_SETTINGS",
        name: "Night light",
        words: &["gece isigi", "mavi isik", "night light"],
    },
    Page {
        action: "android.settings.DARK_THEME_SETTINGS",
        name: "Dark theme",
        words: &["karanlik tema", "koyu tema", "dark theme", "dark mode"],
    },
    Page {
        action: "android.intent.action.SET_WALLPAPER",
        name: "Wallpaper",
        words: &["duvar kagidi", "wallpaper"],
    },
    Page {
        action: "android.settings.SETTINGS",
        name: "Settings",
        words: &["ayarlar", "settings"],
    },
];

/// What the whole query is, when it is a question the phone answers: the
/// screen is then about the answer, the files a small part beneath it or
/// none at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    Sum,
    Timer,
    Number,
    Address,
    /// A settings page's word written whole; a word begun still searches as
    /// any word does, its pages offered beside.
    Settings,
}

impl Asked {
    /// The query is all the answer: no file, no order, no count.
    pub fn alone(self) -> bool {
        matches!(self, Asked::Sum | Asked::Timer)
    }

    /// What it is, a msgid: said where the status line says what was found.
    pub fn name(self) -> &'static str {
        match self {
            Asked::Sum => "Calculation",
            Asked::Timer => "Timer",
            Asked::Number => "Phone number",
            Asked::Address => "Web address",
            Asked::Settings => "Settings page",
        }
    }
}

/// The question `query` is, whole. A number before a sum: `0532-111-22-33`
/// is dialled, not taken away.
pub(crate) fn asked(query: &str) -> Option<Asked> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    if number(q).is_some() {
        return Some(Asked::Number);
    }
    if scour_websearch::evaluate_with_percent(q).is_some() {
        return Some(Asked::Sum);
    }
    if timer(q).is_some() {
        return Some(Asked::Timer);
    }
    if scour_websearch::address(q).is_some() {
        return Some(Asked::Address);
    }
    let typed = folded(q);
    PAGES
        .iter()
        .any(|p| p.words.contains(&typed.as_str()))
        .then_some(Asked::Settings)
}

/// The most settings pages offered at once.
const MOST_PAGES: usize = 3;

/// The answers `text` gives: the name field's words, no filter among them.
/// Settings pages first, the best of them lowest; the timer and the number
/// nearest the thumb.
pub(crate) fn answers(text: &str) -> Vec<Answer> {
    let text = text.trim();
    let mut out: Vec<Answer> = pages(text)
        .into_iter()
        .rev()
        .map(Answer::Settings)
        .collect();
    if let Some(n) = number(text) {
        out.push(Answer::Number(n));
    }
    if let Some(s) = timer(text) {
        out.push(Answer::Timer(s));
    }
    out
}

/// Lower case and without marks, as the words are written.
fn folded(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            c => c,
        })
        .collect()
}

/// The settings pages whose words begin with what was typed: three letters
/// at least, or a word written whole. A word written whole comes first.
fn pages(text: &str) -> Vec<&'static Page> {
    let typed = folded(text);
    let long = typed.chars().count() >= 3;
    if typed.chars().count() < 2 {
        return Vec::new();
    }
    let whole = |p: &Page| p.words.contains(&typed.as_str());
    let mut found: Vec<&'static Page> = PAGES
        .iter()
        .filter(|p| whole(p) || (long && p.words.iter().any(|w| w.starts_with(&typed))))
        .collect();
    found.sort_by_key(|p| !whole(p));
    found.truncate(MOST_PAGES);
    found
}

/// A number as the phone would dial it: digits, spaces, dashes and
/// brackets, ten digits to fifteen — or seven with a `+` before them. A
/// date or a file's number is shorter.
fn number(text: &str) -> Option<String> {
    let mut digits = 0;
    for (i, c) in text.chars().enumerate() {
        match c {
            '0'..='9' => digits += 1,
            '+' if i == 0 => {}
            ' ' | '-' | '(' | ')' => {}
            _ => return None,
        }
    }
    let least = if text.starts_with('+') { 7 } else { 10 };
    (least..=15).contains(&digits).then(|| text.to_owned())
}

/// A duration as a timer is asked for: `5m`, `1h 30m`, `45s`, `5dk`,
/// `1sa 30dk`, `10 dakika`. Up to a day.
fn timer(text: &str) -> Option<u32> {
    let t = folded(text);
    let mut rest = t.as_str().trim();
    let mut total: u64 = 0;
    let mut parts = 0;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            return None;
        }
        let n: u64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let unit = rest
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(rest.len());
        let seconds = match &rest[..unit] {
            "s" | "sec" | "secs" | "second" | "seconds" | "sn" | "saniye" => 1,
            "m" | "min" | "mins" | "minute" | "minutes" | "dk" | "dak" | "dakika" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" | "sa" | "saat" => 3600,
            _ => return None,
        };
        rest = rest[unit..].trim_start();
        total = total.saturating_add(n.saturating_mul(seconds));
        parts += 1;
    }
    u32::try_from(total)
        .ok()
        .filter(|&t| parts > 0 && t > 0 && t <= 24 * 3600)
}

/// A timer's row, a msgid whole for each set of units a length has — so a
/// language puts its own ending on the last of them ("5 dakikalık") — and
/// the hours, minutes and seconds it fills in.
pub(crate) fn timer_said(seconds: u32) -> (&'static str, [u32; 3]) {
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    let id = match (h > 0, m > 0, s > 0) {
        (true, false, false) => "Set a {h} hr timer",
        (false, true, false) => "Set a {m} min timer",
        (false, false, true) => "Set a {s} sec timer",
        (true, true, false) => "Set a {h} hr {m} min timer",
        (true, false, true) => "Set a {h} hr {s} sec timer",
        (false, true, true) => "Set a {m} min {s} sec timer",
        _ => "Set a {h} hr {m} min {s} sec timer",
    };
    (id, [h, m, s])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_is_asked_for_in_either_language() {
        assert_eq!(timer("5m"), Some(300));
        assert_eq!(timer("1h 30m"), Some(5400));
        assert_eq!(timer("45s"), Some(45));
        assert_eq!(timer("5dk"), Some(300));
        assert_eq!(timer("1sa 30dk"), Some(5400));
        assert_eq!(timer("10 dakika"), Some(600));
        assert_eq!(timer("90 SN"), Some(90));
        assert_eq!(timer("5"), None);
        assert_eq!(timer("5 elma"), None);
        assert_eq!(timer("m5"), None);
        assert_eq!(timer("25sa"), None);
        assert_eq!(timer("99999999999999999999h"), None);
        assert_eq!(timer_said(5400), ("Set a {h} hr {m} min timer", [1, 30, 0]));
        assert_eq!(timer_said(300), ("Set a {m} min timer", [0, 5, 0]));
    }

    #[test]
    fn a_number_is_offered_as_it_is_written() {
        assert_eq!(number("0532 111 22 33").as_deref(), Some("0532 111 22 33"));
        assert_eq!(
            number("+90 (532) 111-22-33").as_deref(),
            Some("+90 (532) 111-22-33")
        );
        assert_eq!(number("5321112233").as_deref(), Some("5321112233"));
        // A year, a date, a file's number: not a phone's.
        assert_eq!(number("2024"), None);
        assert_eq!(number("20241205"), None);
        assert_eq!(number("05-12-2026"), None);
        assert_eq!(number("05.12.2026 1234"), None);
        assert_eq!(number("12a45678901"), None);
    }

    #[test]
    fn a_query_that_is_a_question_says_which() {
        assert_eq!(asked("80+20%"), Some(Asked::Sum));
        assert_eq!(asked("5dk"), Some(Asked::Timer));
        assert_eq!(asked("0532 111 22 33"), Some(Asked::Number));
        assert_eq!(asked("0532-111-22-33"), Some(Asked::Number));
        assert_eq!(asked("example.com"), Some(Asked::Address));
        assert_eq!(asked("Wi-Fi"), Some(Asked::Settings));
        // A word begun, a year, a file's name, a filter: a search.
        assert_eq!(asked("blue"), None);
        assert_eq!(asked("2024"), None);
        assert_eq!(asked("rapor.pdf"), None);
        assert_eq!(asked("kind:image"), None);
        assert!(Asked::Sum.alone() && Asked::Timer.alone() && !Asked::Number.alone());
    }

    #[test]
    fn settings_pages_are_found_by_their_words() {
        let names = |t: &str| pages(t).iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names("wifi"), ["Wi-Fi"]);
        assert_eq!(names("Bluet"), ["Bluetooth"]);
        assert_eq!(names("pil"), ["Battery", "Battery saver"]);
        assert_eq!(names("klavye"), ["Keyboard"]);
        assert_eq!(names("erişim"), ["Hotspot"]);
        assert_eq!(names("karanlık"), ["Dark theme"]);
        assert_eq!(names("geliştirici"), ["Developer options"]);
        assert_eq!(names("uçak"), ["Airplane mode"]);
        assert_eq!(names("ses"), ["Sound", "Do not disturb"]);
        assert_eq!(names("dil"), ["Language"]);
        // Two letters only find a word written whole.
        assert_eq!(names("ag"), ["Network"]);
        assert!(names("ba").is_empty());
        assert!(names("rapor").is_empty());
        // Every answer the query gives, in order.
        assert_eq!(answers("5dk"), vec![Answer::Timer(300)]);
        assert_eq!(
            answers("0532 111 22 33"),
            vec![Answer::Number("0532 111 22 33".into())]
        );
        assert!(answers("").is_empty());
    }
}
