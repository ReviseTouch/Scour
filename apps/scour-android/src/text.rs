//! The phone's words, from the catalogue every face reads.

use scour_core::Catalog;
use scour_i18n::Catalogue;

pub(crate) struct Words {
    cat: Catalogue,
}

impl Words {
    pub fn new(language: &str) -> Words {
        Words {
            cat: Catalogue::for_language(language),
        }
    }

    pub fn get(&self, msgid: &str) -> String {
        self.cat.get(msgid).into_owned()
    }

    /// `msgid` with each `{key}` filled.
    pub fn with(&self, msgid: &str, fill: &[(&str, &str)]) -> String {
        fill.iter().fold(self.get(msgid), |s, (k, v)| {
            s.replace(&format!("{{{k}}}"), v)
        })
    }

    /// A decimal written with a comma, as Turkish writes it.
    pub fn comma(&self) -> bool {
        self.cat.language() == "tr"
    }
}
