//! The applications a query names, as the strip and the grid draw them.

use crate::{AppCell, AppRow};
use scour_apps::{App, Runs};
use scour_ui::apps::{Ask, Named, ONLY, STRIP, ask_from_a_letter, order};
use slint::{ModelRc, VecModel};
use std::collections::HashMap;
use std::path::Path;

pub(crate) struct Apps {
    pub installed: Vec<App>,
    runs: Runs,
    icons: HashMap<String, Option<slint::Image>>,
}

impl Apps {
    pub fn new(home: &Path) -> Apps {
        Apps {
            installed: Vec::new(),
            runs: Runs::open(&home.join("runs")),
            icons: HashMap::new(),
        }
    }

    /// What `query` names, and whether it asked for applications alone: four
    /// on words from the first letter, every one on `app:`, and the four
    /// started most while nothing is typed.
    pub fn pick(&self, query: &str, now: i64) -> (bool, Vec<App>) {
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
            Ask::Only(words) => (true, order(&words, &named, now, ONLY)),
            Ask::No if query.trim().is_empty() => (
                false,
                order(&[], &named, now, STRIP)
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
