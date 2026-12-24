//! The phone's own settings, one `key=value` a line in its data folder. Only
//! what is set here so far; the rest of the settings page (docs/ANDROID.md
//! §8) comes with what it sets.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    /// An engine's id from `scour_websearch::ENGINES`, `system`, or
    /// `custom` for the address below.
    pub engine: String,
    /// The person's own engine: an address with `%s` where the words go.
    pub engine_url: String,
    /// Suggestions as the words are typed: every letter leaves the phone, so
    /// off until turned on.
    pub suggest: bool,
    /// The first screen was closed with access given: it is not shown at
    /// start again, only from the settings.
    pub welcomed: bool,
    /// A found row's tap shows its preview; off, it opens the file. The
    /// icon previews either way.
    pub peek_on_tap: bool,
    /// Horizontal strip of sibling files along the bottom of the preview,
    /// centered on the open file.
    pub folder_strip: bool,
    /// The order found files come in: `modified`, newest first; `name`;
    /// `size`, biggest first.
    pub sort: String,
    /// Only the person's own files are shown: the service's `reach`, told at
    /// each start and when it changes.
    pub own: bool,
    /// Searches are remembered, in the list every face shares.
    pub remember: bool,
    /// Remembered searches open automatically when the empty field is focused;
    /// off by default so the keyboard leaves room for files, opened by button.
    pub past_auto: bool,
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
    /// The permission as last seen. A grant seen after none is a yes,
    /// given in the system's settings as much as in its window, and turns
    /// the search on (`book::seen`); "Off" chosen later stands while the
    /// grant does.
    pub contacts_granted: bool,
    /// The order `app:` lists every application in: `name`, A to Z, the
    /// way a launcher's drawer is read; `installed`, the newest first.
    pub app_sort: String,
    /// What the strip shows while nothing is typed, after the pinned: the
    /// last started (`recent`), the most started (`frequent`), both weighed
    /// as before (`both`), or that as it stands, nothing more counted
    /// (`frozen`).
    pub app_history: String,
    /// One application found and nothing else: it is started without a
    /// tap. Off, as a launcher that starts something unasked surprises.
    pub open_alone: bool,
    /// The keyboard is up when Scour opens, the field ready to type in.
    pub keyboard: bool,
    /// When the window turns sideways with the phone: `screen`, on a large
    /// screen only (a tablet, a foldable opened), a phone kept upright;
    /// `never`; `always`. `Scour.java` reads it itself, before the window.
    pub turn: String,
    /// The notifications waiting counted on each application's icon. On, but
    /// nothing is counted until the person allows the listener in the
    /// system's settings; `Scour.java` reads it itself.
    pub badges: bool,
    /// The missed calls on the empty query's screen (§10): `who`, from the
    /// call log, a permission of its own the system asks on this choice;
    /// `count`, from the phone app's notification, which the listener
    /// above counts with no other; `off`.
    pub missed: String,
    /// As `contacts_refused` and `contacts_granted`, for the call log: a
    /// grant seen after none chooses `who` (`calls::seen`).
    pub calls_refused: bool,
    pub calls_granted: bool,
    /// The messages not yet read, likewise: `who` wrote, from the phone's
    /// store of messages, their words never read; `count`, from the
    /// messaging app's notification; `off`. The same answers as `missed`.
    pub texts: String,
    pub texts_refused: bool,
    pub texts_granted: bool,
}

/// The missed calls' answers, as the setting offers them.
pub(crate) const MISSED: [&str; 3] = ["who", "count", "off"];

/// The history's modes, as the setting offers them.
pub(crate) const APP_HISTORIES: [&str; 4] = ["both", "recent", "frequent", "frozen"];

/// When the window turns, as the setting offers them.
pub(crate) const TURNS: [&str; 3] = ["screen", "never", "always"];

/// The orders the status line's word goes through, a tap each.
pub(crate) const SORTS: [&str; 3] = ["modified", "name", "size"];

/// The same for the applications, while `app:` lists them.
pub(crate) const APP_SORTS: [&str; 2] = ["name", "installed"];

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: scour_websearch::DEFAULT.to_owned(),
            engine_url: String::new(),
            suggest: false,
            welcomed: false,
            peek_on_tap: true,
            folder_strip: true,
            sort: SORTS[0].to_owned(),
            own: false,
            remember: true,
            past_auto: false,
            ahead: true,
            contacts: false,
            contacts_refused: false,
            contacts_granted: false,
            app_sort: APP_SORTS[0].to_owned(),
            app_history: APP_HISTORIES[0].to_owned(),
            open_alone: false,
            keyboard: true,
            turn: TURNS[0].to_owned(),
            badges: true,
            missed: MISSED[1].to_owned(),
            calls_refused: false,
            calls_granted: false,
            texts: MISSED[1].to_owned(),
            texts_refused: false,
            texts_granted: false,
        }
    }
}

impl Settings {
    pub fn load(home: &Path) -> Settings {
        std::fs::read_to_string(file(home))
            .map(|text| Settings::parse(&text))
            .unwrap_or_default()
    }

    /// The settings `key=value` lines give; a key not known, or a value not
    /// one of its own, leaves the default.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key.trim() {
                "engine" => s.engine = value.trim().to_owned(),
                "engine-url" => s.engine_url = value.trim().to_owned(),
                "suggest" => s.suggest = value.trim() == "on",
                "welcomed" => s.welcomed = value.trim() == "yes",
                "tap" => s.peek_on_tap = value.trim() != "open",
                "folder-strip" => s.folder_strip = value.trim() != "off",
                "sort" if SORTS.contains(&value.trim()) => s.sort = value.trim().to_owned(),
                "reach" => s.own = value.trim() == "mine",
                "history" => s.remember = value.trim() != "off",
                "past-auto" => s.past_auto = value.trim() == "on",
                "ahead" => s.ahead = value.trim() != "off",
                "contacts" => s.contacts = value.trim() == "on",
                "contacts-refused" => s.contacts_refused = value.trim() == "yes",
                "contacts-granted" => s.contacts_granted = value.trim() == "yes",
                "app-sort" if APP_SORTS.contains(&value.trim()) => {
                    s.app_sort = value.trim().to_owned();
                }
                "app-history" if APP_HISTORIES.contains(&value.trim()) => {
                    s.app_history = value.trim().to_owned();
                }
                "open-alone" => s.open_alone = value.trim() == "on",
                "keyboard" => s.keyboard = value.trim() != "off",
                "turn" if TURNS.contains(&value.trim()) => s.turn = value.trim().to_owned(),
                "badges" => s.badges = value.trim() != "off",
                "missed" if MISSED.contains(&value.trim()) => s.missed = value.trim().to_owned(),
                "calls-refused" => s.calls_refused = value.trim() == "yes",
                "calls-granted" => s.calls_granted = value.trim() == "yes",
                "texts" if MISSED.contains(&value.trim()) => s.texts = value.trim().to_owned(),
                "texts-refused" => s.texts_refused = value.trim() == "yes",
                "texts-granted" => s.texts_granted = value.trim() == "yes",
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, home: &Path) {
        let part = file(home).with_extension("part");
        let _ = std::fs::create_dir_all(home);
        if std::fs::write(&part, self.text()).is_ok() {
            let _ = std::fs::rename(part, file(home));
        }
    }

    /// As `save` writes them, a `key=value` a line.
    pub fn text(&self) -> String {
        format!(
            "engine={}\nsuggest={}\nwelcomed={}\ntap={}\nfolder-strip={}\nsort={}\nreach={}\nhistory={}\npast-auto={}\nahead={}\ncontacts={}\ncontacts-refused={}\ncontacts-granted={}\napp-sort={}\napp-history={}\nopen-alone={}\nkeyboard={}\nturn={}\nbadges={}\nmissed={}\ncalls-refused={}\ncalls-granted={}\ntexts={}\ntexts-refused={}\ntexts-granted={}\nengine-url={}\n",
            self.engine,
            if self.suggest { "on" } else { "off" },
            if self.welcomed { "yes" } else { "no" },
            if self.peek_on_tap { "preview" } else { "open" },
            if self.folder_strip { "on" } else { "off" },
            self.sort,
            if self.own { "mine" } else { "whole" },
            if self.remember { "on" } else { "off" },
            if self.past_auto { "on" } else { "off" },
            if self.ahead { "charging" } else { "off" },
            if self.contacts { "on" } else { "off" },
            if self.contacts_refused { "yes" } else { "no" },
            if self.contacts_granted { "yes" } else { "no" },
            self.app_sort,
            self.app_history,
            if self.open_alone { "on" } else { "off" },
            if self.keyboard { "on" } else { "off" },
            self.turn,
            if self.badges { "on" } else { "off" },
            self.missed,
            if self.calls_refused { "yes" } else { "no" },
            if self.calls_granted { "yes" } else { "no" },
            self.texts,
            if self.texts_refused { "yes" } else { "no" },
            if self.texts_granted { "yes" } else { "no" },
            self.engine_url,
        )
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
            contacts_granted: true,
            ..Settings::default()
        };
        on.save(&home);
        assert_eq!(Settings::load(&home), on);
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }

    #[test]
    fn applications_are_by_name_until_another_order_is_chosen() {
        let home = std::env::temp_dir().join(format!("scour-phone-apps-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&home);
        std::fs::write(file(&home), "app-sort=sideways\n").unwrap();
        assert_eq!(Settings::load(&home).app_sort, "name");
        let newest = Settings {
            app_sort: "installed".to_owned(),
            ..Settings::default()
        };
        newest.save(&home);
        assert_eq!(Settings::load(&home), newest);
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }

    #[test]
    fn the_launchers_choices_start_as_before_and_are_kept() {
        let home = std::env::temp_dir().join(format!("scour-phone-launch-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&home);
        std::fs::write(file(&home), "app-history=sometimes\n").unwrap();
        let read = Settings::load(&home);
        assert_eq!(read.app_history, "both");
        assert!(!read.open_alone && read.keyboard);
        let chosen = Settings {
            engine: "custom".to_owned(),
            engine_url: "https://ara.example/?q=%s".to_owned(),
            app_history: "frozen".to_owned(),
            open_alone: true,
            keyboard: false,
            ..Settings::default()
        };
        chosen.save(&home);
        assert_eq!(Settings::load(&home), chosen);
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }

    #[test]
    fn everything_is_shown_until_ones_own_is_chosen_and_that_stays() {
        assert!(!Settings::parse("").own);
        let own = Settings {
            own: true,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&own.text()), own);
        assert!(!Settings::parse("reach=other\n").own);
    }

    #[test]
    fn folder_strip_is_on_until_turned_off_and_round_trips() {
        assert!(Settings::parse("tap=preview\n").folder_strip);
        let off = Settings {
            folder_strip: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&off.text()).folder_strip);
        let on = Settings::default();
        assert!(Settings::parse(&on.text()).folder_strip);
    }

    #[test]
    fn recent_searches_record_by_default_without_opening_automatically() {
        let parsed = Settings::parse("history=on\n");
        assert!(parsed.remember && !parsed.past_auto);
        let auto = Settings {
            past_auto: true,
            ..Settings::default()
        };
        assert!(Settings::parse(&auto.text()).past_auto);
    }
}
