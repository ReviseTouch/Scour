//! The settings carried to another phone, or past a reinstall: the settings
//! page's choices and the applications' sheets' in one file in Download,
//! which the person can see, copy and send. There is no file picker without
//! Java, and the app reads the storage whole already: so one name, in one
//! place.
//!
//! What is the phone's own stays as it is here: whether the first screen
//! was closed, what the system answered for the address book, and the two
//! switches that are consents — suggestions send every letter typed, the
//! address book is a permission. A file read turns neither on.

use crate::own::Own;
use crate::settings::Settings;

/// The file's name in Download.
pub(crate) const NAME: &str = "scour-settings.txt";

const SETTINGS: &str = "[phone.conf]";
const APPS: &str = "[apps.tsv]";

/// The file as it is written.
pub(crate) fn written(settings: &Settings, own: &Own) -> String {
    format!(
        "# Scour's settings on the phone; Settings, \"Read from the file\" takes them back.\n\
         {SETTINGS}\n{}{APPS}\n{}",
        settings.text(),
        own.text()
    )
}

/// The settings and the choices `text` carries, laid over what this phone
/// keeps as its own; none when it is not such a file.
pub(crate) fn read(text: &str, here: &Settings) -> Option<(Settings, Own)> {
    let mut part = None;
    let (mut settings, mut apps) = (String::new(), String::new());
    for line in text.lines() {
        match line.trim() {
            SETTINGS => part = Some(&mut settings),
            APPS => part = Some(&mut apps),
            _ => {
                if let Some(to) = part.as_mut() {
                    to.push_str(line);
                    to.push('\n');
                }
            }
        }
    }
    part?;
    let mut s = Settings::parse(&settings);
    s.welcomed = here.welcomed;
    s.suggest = here.suggest;
    s.contacts = here.contacts;
    s.contacts_refused = here.contacts_refused;
    s.contacts_granted = here.contacts_granted;
    // Who called is read from the call log: a file chooses it for no phone
    // that has not; less than that it may choose.
    if s.missed == "who" && here.missed != "who" {
        s.missed.clone_from(&here.missed);
    }
    s.calls_refused = here.calls_refused;
    s.calls_granted = here.calls_granted;
    // Likewise who wrote.
    if s.texts == "who" && here.texts != "who" {
        s.texts.clone_from(&here.texts);
    }
    s.texts_refused = here.texts_refused;
    s.texts_granted = here.texts_granted;
    Some((s, Own::parse(&apps)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_written_is_read_back_but_not_the_phones_own() {
        let mut there = Settings {
            engine: "custom".into(),
            engine_url: "https://example.org/?q=%s".into(),
            app_history: "frequent".into(),
            open_alone: true,
            keyboard: false,
            turn: "always".into(),
            badges: false,
            sort: "size".into(),
            suggest: true,
            contacts: true,
            welcomed: true,
            missed: "who".into(),
            texts: "who".into(),
            ..Settings::default()
        };
        there.contacts_granted = true;
        there.calls_granted = true;
        there.texts_granted = true;
        let mut own = Own::default();
        Own::flip(&mut own.pinned, "a/.A");
        Own::flip(&mut own.hidden, "b/.B");
        own.rename("a/.A", "Bankam", "Bank");
        own.tag("a/.A", "banka iş");
        let file = written(&there, &own);

        let here = Settings::default();
        let (s, o) = read(&file, &here).expect("a settings file");
        assert_eq!(o, own);
        assert_eq!(s.engine_url, there.engine_url);
        assert_eq!(
            (
                s.app_history.as_str(),
                s.open_alone,
                s.keyboard,
                s.sort.as_str(),
                s.turn.as_str(),
                s.badges
            ),
            ("frequent", true, false, "size", "always", false)
        );
        // Consents and what the system answered stay this phone's.
        assert!(!s.suggest && !s.contacts && !s.welcomed && !s.contacts_granted);
        assert_eq!((s.missed.as_str(), s.calls_granted), ("count", false));
        assert_eq!((s.texts.as_str(), s.texts_granted), ("count", false));
        let off = Settings {
            missed: "off".into(),
            texts: "off".into(),
            ..Settings::default()
        };
        let (s, _) = read(&written(&off, &Own::default()), &here).unwrap();
        assert_eq!(s.missed, "off");
        assert_eq!(s.texts, "off");

        // Anything else is not taken for one.
        assert!(read("engine=custom\nsuggest=on\n", &here).is_none());
        assert!(read("", &here).is_none());
        // A file with the applications' part alone keeps the defaults.
        let (s, o) = read("[apps.tsv]\npin\tc/.C\n", &here).unwrap();
        assert_eq!(
            (s, o.pinned),
            (Settings::default(), vec!["c/.C".to_owned()])
        );
    }
}
