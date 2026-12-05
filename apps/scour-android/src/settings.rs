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
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: scour_websearch::DEFAULT.to_owned(),
            suggest: false,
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
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, home: &Path) {
        let text = format!(
            "engine={}\nsuggest={}\n",
            self.engine,
            if self.suggest { "on" } else { "off" }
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
