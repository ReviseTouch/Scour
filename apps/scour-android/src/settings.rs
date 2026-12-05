//! The phone's own settings, one `key=value` a line in its data folder. Only
//! what is set here so far; the rest of the settings page (docs/ANDROID.md
//! §8) comes with what it sets.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    /// An engine's id from `scour_websearch::ENGINES`, or `system`.
    pub engine: String,
    /// Suggestions as the words are typed: every letter leaves the phone, so
    /// off until turned on.
    pub suggest: bool,
    /// The first screen was closed with access given: it is not shown at
    /// start again, only from the settings.
    pub welcomed: bool,
    /// A found row's tap shows its preview; off, it opens the file. The
    /// icon previews either way.
    pub peek_on_tap: bool,
    /// The order found files come in: `modified`, newest first; `name`;
    /// `size`, biggest first.
    pub sort: String,
    /// Searches are remembered, in the list every face shares, and the
    /// empty field offers them again.
    pub remember: bool,
    /// Documents read before they are searched for, on the charger only:
    /// the service's `texts_ahead`, told at each start.
    pub ahead: bool,
    /// The address book searched beside the files. Off until turned on: it
    /// is a permission of its own, for something the app is not first for,
    /// and the system asks it only on the person's tap of the switch.
    pub contacts: bool,
    /// The system's window was answered no once. A second no is final: the
    /// system shows no window again, and only the app's page in the
    /// settings can give it. The system's own answer (`may_ask_again`) is
    /// the same before the first question and after the last no; this is
    /// what tells the two apart.
    pub contacts_refused: bool,
}

/// The orders the status line's word goes through, a tap each.
pub(crate) const SORTS: [&str; 3] = ["modified", "name", "size"];

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: scour_websearch::DEFAULT.to_owned(),
            suggest: false,
            welcomed: false,
            peek_on_tap: true,
            sort: SORTS[0].to_owned(),
            remember: true,
            ahead: true,
            contacts: false,
            contacts_refused: false,
        }
    }
}

impl Settings {
    pub fn load(home: &Path) -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(file(home)) else {
            return s;
        };
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key.trim() {
                "engine" => s.engine = value.trim().to_owned(),
                "suggest" => s.suggest = value.trim() == "on",
                "welcomed" => s.welcomed = value.trim() == "yes",
                "tap" => s.peek_on_tap = value.trim() != "open",
                "sort" if SORTS.contains(&value.trim()) => s.sort = value.trim().to_owned(),
                "history" => s.remember = value.trim() != "off",
                "ahead" => s.ahead = value.trim() != "off",
                "contacts" => s.contacts = value.trim() == "on",
                "contacts-refused" => s.contacts_refused = value.trim() == "yes",
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, home: &Path) {
        let text = format!(
            "engine={}\nsuggest={}\nwelcomed={}\ntap={}\nsort={}\nhistory={}\nahead={}\ncontacts={}\ncontacts-refused={}\n",
            self.engine,
            if self.suggest { "on" } else { "off" },
            if self.welcomed { "yes" } else { "no" },
            if self.peek_on_tap { "preview" } else { "open" },
            self.sort,
            if self.remember { "on" } else { "off" },
            if self.ahead { "charging" } else { "off" },
            if self.contacts { "on" } else { "off" },
            if self.contacts_refused { "yes" } else { "no" },
        );
        let part = file(home).with_extension("part");
        let _ = std::fs::create_dir_all(home);
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(part, file(home));
        }
    }
}

fn file(home: &Path) -> PathBuf {
    home.join("phone.conf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_ahead_is_on_until_turned_off_and_stays_off() {
        let home = std::env::temp_dir().join(format!("scour-phone-conf-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&home);
        std::fs::write(file(&home), "history=on\n").unwrap();
        assert!(Settings::load(&home).ahead);
        let off = Settings {
            ahead: false,
            ..Settings::default()
        };
        off.save(&home);
        assert_eq!(Settings::load(&home), off);
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }

    #[test]
    fn contacts_are_off_until_turned_on_and_stay_as_set() {
        let home =
            std::env::temp_dir().join(format!("scour-phone-contacts-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&home);
        std::fs::write(file(&home), "history=on\n").unwrap();
        assert!(!Settings::load(&home).contacts);
        let on = Settings {
            contacts: true,
            contacts_refused: true,
            ..Settings::default()
        };
        on.save(&home);
        assert_eq!(Settings::load(&home), on);
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }
}
