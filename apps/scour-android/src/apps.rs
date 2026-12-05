//! The applications a query names, as the strip and the grid draw them.

use crate::{AppCell, AppRow};
use scour_apps::{App, Runs};
use scour_ui::apps::{Ask, Named, STRIP, ask_from_a_letter, order};
use slint::{ModelRc, VecModel};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;

/// Where the tile that lists every application stands among the cells.
pub(crate) const ALL: i32 = -1;

pub(crate) struct Apps {
    pub installed: Vec<App>,
    /// When each package was first installed, in seconds; empty where the
    /// system does not say, and every application is then as old.
    pub since: HashMap<String, i64>,
    runs: Runs,
    icons: HashMap<String, Option<slint::Image>>,
}

impl Apps {
    pub fn new(home: &Path) -> Apps {
        Apps {
            installed: Vec::new(),
            since: HashMap::new(),
            runs: Runs::open(&home.join("runs")),
            icons: HashMap::new(),
        }
    }

    /// What `query` names, and whether it asked for applications alone: four
    /// on words from the first letter; on `app:` every one the words leave,
    /// in the order `sort` names, all of them; and while nothing is typed
    /// the three started most, the strip's last place being the tile that
    /// lists them all.
    pub fn pick(&self, query: &str, now: i64, sort: &str, language: &str) -> (bool, Vec<App>) {
        let named: Vec<Named> = self
            .installed
            .iter()
            .map(|a| {
                let r = self.runs.get(&a.id).unwrap_or_default();
                Named {
                    name: &a.name,
                    also: &a.also,
                    count: r.count,
                    last: r.last,
                }
            })
            .collect();
        let (only, picked) = match ask_from_a_letter(query) {
            Ask::Above(words) => (false, order(&words, &named, now, STRIP)),
            Ask::Only(words) => (
                true,
                self.sorted(order(&words, &named, now, usize::MAX), sort, language),
            ),
            Ask::No if query.trim().is_empty() => (
                false,
                order(&[], &named, now, STRIP - 1)
                    .into_iter()
                    .filter(|&i| named[i].count > 0)
                    .collect(),
            ),
            Ask::No => (false, Vec::new()),
        };
        (
            only,
            picked
                .into_iter()
                .map(|i| self.installed[i].clone())
                .collect(),
        )
    }

    /// `picked` in the order `sort` names: by name in the reader's
    /// alphabet, or the newest installed first.
    fn sorted(&self, mut picked: Vec<usize>, sort: &str, language: &str) -> Vec<usize> {
        let turkish = language == "tr";
        let name = |i: usize| alphabet(&self.installed[i].name, turkish);
        if sort == "installed" {
            picked.sort_by_cached_key(|&i| (Reverse(self.since(&self.installed[i])), name(i)));
        } else {
            picked.sort_by_cached_key(|&i| name(i));
        }
        picked
    }

    /// When `app`'s package was first installed; 0 when not known.
    fn since(&self, app: &App) -> i64 {
        let package = app.id.split_once('/').map_or(app.id.as_str(), |(p, _)| p);
        self.since.get(package).copied().unwrap_or(0)
    }

    pub fn cell(&mut self, at: usize, app: &App) -> AppCell {
        let icon = self.icon(&app.icon);
        AppCell {
            at: at as i32,
            name: app.name.as_str().into(),
            letter: app
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_default()
                .into(),
            iconed: icon.is_some(),
            icon: icon.unwrap_or_default(),
            all: false,
        }
    }

    /// The strip's tile that lists every application: `app:` in a tap.
    pub fn all_cell(name: String) -> AppCell {
        AppCell {
            at: ALL,
            name: name.into(),
            letter: Default::default(),
            icon: Default::default(),
            iconed: false,
            all: true,
        }
    }

    /// An icon drawn to a file, read once; a theme's name is not looked up
    /// here, and its application gets its letter.
    fn icon(&mut self, path: &str) -> Option<slint::Image> {
        if !path.starts_with('/') {
            return None;
        }
        self.icons
            .entry(path.to_owned())
            .or_insert_with(|| slint::Image::load_from_path(Path::new(path)).ok())
            .clone()
    }

    /// The icon of the installed app `package` is: what an account it adds
    /// is drawn with.
    pub fn icon_of(&mut self, package: &str) -> Option<slint::Image> {
        let prefix = format!("{package}/");
        let path = self
            .installed
            .iter()
            .find(|a| a.id.starts_with(&prefix))?
            .icon
            .clone();
        self.icon(&path)
    }

    pub fn started(&mut self, app: &App, now: i64) {
        let _ = self.runs.record(&app.id, None, now);
    }
}

/// The grid in rows of four, the first four — the most started — in the
/// bottom row, under the thumb.
pub(crate) fn rows(cells: Vec<AppCell>) -> Vec<AppRow> {
    let mut rows: Vec<AppRow> = cells
        .chunks(4)
        .map(|c| AppRow {
            cells: ModelRc::new(VecModel::from(c.to_vec())),
        })
        .collect();
    rows.reverse();
    rows
}

/// `query` with `app:` in front, the rest kept; or taken out where it
/// stands: the "+" page's row turns the listing on and off.
pub(crate) fn listing(query: &str) -> String {
    let mut out = String::new();
    let mut had = false;
    for t in scour_ui::lens::terms(query) {
        if t.field == Some("app") && !t.not {
            had = true;
            continue;
        }
        out.push(' ');
        out.push_str(&query[t.start..t.end]);
    }
    let rest = out.trim();
    match (had, rest.is_empty()) {
        (true, _) => format!("{rest} ").trim_start().to_owned(),
        (false, true) => "app: ".to_owned(),
        (false, false) => format!("app: {rest} "),
    }
}

/// A name as the reader's alphabet orders it, letter by letter. In Turkish
/// ç, ğ, ö, ş and ü come after their plain letter and ı before i, as the
/// alphabet has them; elsewhere a mark weighs nothing and `é` stands with
/// `e`. Digits before letters, the Latin letters before every other script.
fn alphabet(name: &str, turkish: bool) -> Vec<u32> {
    let mut key = Vec::with_capacity(name.len());
    for c in name.chars() {
        let lower: char = match c {
            'I' if turkish => 'ı',
            'İ' => 'i',
            _ => c.to_lowercase().next().unwrap_or(c),
        };
        let (base, after) = match lower {
            'ç' if turkish => ('c', 1),
            'ğ' if turkish => ('g', 1),
            'ö' if turkish => ('o', 1),
            'ş' if turkish => ('s', 1),
            'ü' if turkish => ('u', 1),
            'ı' if turkish => ('h', 3),
            other => (plain(other), 0),
        };
        key.push(if base.is_ascii_lowercase() {
            0x100 + (base as u32) * 4 + after
        } else if base.is_alphanumeric() && !base.is_ascii_digit() {
            0x1000 + base as u32
        } else {
            base as u32
        });
    }
    key
}

/// A Latin letter without its mark: the few a name on a phone carries.
fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' => 'e',
        'ğ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ı' => 'i',
        'ñ' | 'ń' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ś' | 'š' | 'ş' => 's',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'ł' => 'l',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(names: &[&str], turkish: bool) -> Vec<String> {
        let mut v: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        v.sort_by_cached_key(|n| alphabet(n, turkish));
        v
    }

    #[test]
    fn names_go_in_the_readers_alphabet() {
        let names = [
            "Zoom",
            "Çeviri",
            "Calendar",
            "Ödeme",
            "Opera",
            "İnstagram",
            "Ilık",
            "Haber",
            "2FA",
        ];
        assert_eq!(
            by(&names, true),
            [
                "2FA",
                "Calendar",
                "Çeviri",
                "Haber",
                "Ilık",
                "İnstagram",
                "Opera",
                "Ödeme",
                "Zoom"
            ]
        );
        // Elsewhere a mark weighs nothing: Ödeme stands with the o's.
        assert_eq!(
            by(&["Zoom", "Ödeme", "Opera", "Ocean"], false),
            ["Ocean", "Ödeme", "Opera", "Zoom"]
        );
    }

    #[test]
    fn the_plus_pages_row_puts_app_in_front_and_takes_it_out() {
        assert_eq!(listing(""), "app: ");
        assert_eq!(listing("whats"), "app: whats ");
        assert_eq!(listing("app: whats"), "whats ");
        assert_eq!(listing("app:"), "");
    }
}
