//! Every key the window and the page answer, in one table. The settings'
//! Keyboard section draws it, and the menu's printed keys are checked against
//! it, so a key that is shown is a key that works.
//!
//! The faces differ where a browser keeps a key for itself (`Ctrl+T` opens a
//! browser tab, so the page's tabs are on `Alt`) or where only one of them has
//! the thing at all. A key line holds its alternatives two spaces apart.

use crate::faces::Face;

/// Where a key sits on the screen of keys: one heading each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Search,
    List,
    Row,
    View,
    Tabs,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Search,
        Group::List,
        Group::Row,
        Group::View,
        Group::Tabs,
    ];

    /// The catalogue key for its heading.
    pub fn msgid(self) -> &'static str {
        match self {
            Group::Search => "Searching",
            Group::List => "Moving through the list",
            Group::Row => "What is selected",
            Group::View => "What is shown",
            Group::Tabs => "Tabs",
        }
    }
}

/// One line of the table.
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    /// The window's keys; empty where the window has no such thing.
    pub window: &'static str,
    /// The page's keys; empty where the page has no such thing.
    pub page: &'static str,
    /// What it does, and the catalogue key for it. The menu's own words where
    /// it is one of the menu's items, so the two cannot say it differently.
    pub msgid: &'static str,
    pub group: Group,
}

impl Shortcut {
    /// This face's keys, empty where it has none.
    pub fn keys(&self, face: Face) -> &'static str {
        match face {
            Face::Page => self.page,
            _ => self.window,
        }
    }
}

const fn both(keys: &'static str, msgid: &'static str, group: Group) -> Shortcut {
    Shortcut {
        window: keys,
        page: keys,
        msgid,
        group,
    }
}

/// The whole table, in the order it is drawn.
pub const KEYS: &[Shortcut] = &[
    // ---- searching -------------------------------------------------------
    Shortcut {
        window: "Ctrl+F  F3  Ctrl+L",
        page: "Ctrl+F  F3",
        msgid: "Back to the query, all of it selected",
        group: Group::Search,
    },
    both(
        "Ctrl+Space",
        "What the term under the caret can become",
        Group::Search,
    ),
    Shortcut {
        window: "Tab",
        page: "",
        msgid: "A new term at the end of the query",
        group: Group::Search,
    },
    both("Alt+↓  Ctrl+H", "Past searches", Group::Search),
    both("Ctrl+G  Ctrl+Shift+F", "Search inside files", Group::Search),
    both(
        "Esc",
        "Close what is open, then drop the selection",
        Group::Search,
    ),
    both("Ctrl+,", "Settings", Group::Search),
    both("F1  Ctrl+/", "These keys", Group::Search),
    // ---- the list --------------------------------------------------------
    both("↑  ↓", "One row up, down", Group::List),
    both("PgUp  PgDn", "A screenful up, down", Group::List),
    both("Home  End", "The first row, the last", Group::List),
    both("Shift+↑  Shift+↓", "Select while moving", Group::List),
    both(
        "Ctrl+A",
        "Every row; while typing, press it twice",
        Group::List,
    ),
    both(
        "Alt+1 … 9",
        "Sort by that column; again, the other way",
        Group::List,
    ),
    // ---- what is selected: the menu's own words --------------------------
    both("Enter", "Open", Group::Row),
    both("Ctrl+Enter", "Open its folder", Group::Row),
    both("Alt+→", "Search this folder", Group::Row),
    both("Alt+←", "Search one folder up", Group::Row),
    both("F2", "Rename…", Group::Row),
    both("Ctrl+C", "Copy the path", Group::Row),
    both("Ctrl+Shift+C", "Copy the name", Group::Row),
    both("Delete", "Move to trash", Group::Row),
    both("Shift+Delete", "Delete permanently…", Group::Row),
    both("Shift+F10  Menu", "Its menu", Group::Row),
    both("Ctrl+S", "Export the list as CSV…", Group::Row),
    // ---- what is shown ---------------------------------------------------
    both("Alt+P  Alt+Enter", "The preview panel", Group::View),
    Shortcut {
        window: "F11",
        page: "",
        msgid: "The preview over the whole window",
        group: Group::View,
    },
    Shortcut {
        window: "Ctrl+P",
        page: "",
        msgid: "Play or pause a sound or a video",
        group: Group::View,
    },
    both("Ctrl+B", "The sidebar", Group::View),
    both(
        "Ctrl+=  Ctrl+-  Ctrl+0",
        "Bigger, smaller, as it was",
        Group::View,
    ),
    // ---- tabs: a browser keeps Ctrl+T and Ctrl+W for its own --------------
    Shortcut {
        window: "Ctrl+T",
        page: "Alt+T",
        msgid: "New tab",
        group: Group::Tabs,
    },
    Shortcut {
        window: "Ctrl+W",
        page: "Alt+W",
        msgid: "Close the tab",
        group: Group::Tabs,
    },
    Shortcut {
        window: "Ctrl+Tab  Ctrl+PgDn",
        page: "Alt+PgDn",
        msgid: "Next tab",
        group: Group::Tabs,
    },
    Shortcut {
        window: "Ctrl+Shift+Tab  Ctrl+PgUp",
        page: "Alt+PgUp",
        msgid: "Previous tab",
        group: Group::Tabs,
    },
    Shortcut {
        window: "Ctrl+1 … 9",
        page: "",
        msgid: "That tab; 9 is the last",
        group: Group::Tabs,
    },
];

/// The alternatives of a key line: `F1  Ctrl+/` is `F1` and `Ctrl+/`.
pub fn alternatives(keys: &str) -> impl Iterator<Item = &str> {
    keys.split("  ").map(str::trim).filter(|k| !k.is_empty())
}

/// One drawn line: a heading where the group changes, then the keys and what
/// they do. Only the lines this face has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// The group's heading on the first line of a group, empty otherwise.
    pub heading: &'static str,
    pub keys: &'static str,
    pub msgid: &'static str,
}

/// The screen of keys for a face, in order.
pub fn lines(face: Face) -> Vec<Line> {
    let mut out = Vec::new();
    for group in Group::ALL {
        let mut first = true;
        for s in KEYS
            .iter()
            .filter(|s| s.group == group && !s.keys(face).is_empty())
        {
            out.push(Line {
                heading: if first { group.msgid() } else { "" },
                keys: s.keys(face),
                msgid: s.msgid,
            });
            first = false;
        }
    }
    out
}

#[cfg(test)]
mod tests;
