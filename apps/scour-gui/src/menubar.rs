//! A Mac's menu bar, in the window's words and with its keys.
//!
//! The bar shows the keys and the window answers them: a press goes past the
//! bar ([`bar`]'s `performKeyEquivalent:`) to the field in use, whose rules —
//! what is selected, which panel is open — would otherwise be written twice.
//! A line picked with the pointer is handed to the same field
//! (`wiring::keys`). Only the system's own keys, ⌘Q and ⌘H and the rest of
//! [`Does::System`], are AppKit's to answer.

use std::ffi::CStr;

/// What a line of a menu does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Does {
    /// Nothing: the rule between two groups.
    Rule,
    /// A line of `scour_ui::shortcuts`, by its id, with the key in force.
    Line(&'static str),
    /// A line of a row's menu, by its id, that no key of the table names.
    Row(&'static str),
    /// A page of the settings (`tool-clicked`).
    Page(&'static str),
    /// A key the field in use answers itself, as the table writes it, and
    /// AppKit's name for the same: what a panel of the system's is told.
    Key(&'static str, &'static CStr),
    /// AppKit's own, and its key; `Meta` is ⌃, which the window has none of.
    System(&'static CStr, &'static str),
    /// Where AppKit lists what other programs offer.
    Services,
}

use Does::{Key, Line, Page, Row, Rule, Services, System};

/// A line's words and what it does. Empty words are the table's own.
type Item = (&'static str, Does);

const RULE: Item = ("", Rule);

/// The menus, in order. The first is headed by the program's name whatever
/// it is called here.
pub(crate) const MENUS: &[(&str, &[Item])] = &[
    (
        "Scour",
        &[
            ("About Scour", Page("about")),
            RULE,
            ("Settings…", Line("settings")),
            RULE,
            ("Services", Services),
            RULE,
            ("Hide Scour", System(c"hide:", "Ctrl+H")),
            (
                "Hide the others",
                System(c"hideOtherApplications:", "Ctrl+Alt+H"),
            ),
            ("Show all", System(c"unhideAllApplications:", "")),
            RULE,
            ("Quit Scour", System(c"terminate:", "Ctrl+Q")),
        ],
    ),
    (
        "File",
        &[
            ("", Line("tab-new")),
            ("", Line("tab-close")),
            ("Close the window", System(c"performClose:", "Ctrl+Shift+W")),
            RULE,
            ("Open", Row("open")),
            ("", Line("folder")),
            ("", Line("search-here")),
            ("", Line("search-up")),
            RULE,
            ("", Line("rename")),
            ("", Line("trash")),
            ("", Line("delete")),
            RULE,
            ("", Line("csv")),
        ],
    ),
    (
        "Edit",
        &[
            ("Undo", Key("Ctrl+Z", c"undo:")),
            ("Redo", Key("Ctrl+Shift+Z", c"redo:")),
            RULE,
            ("Cut", Key("Ctrl+X", c"cut:")),
            ("Copy", Key("Ctrl+C", c"copy:")),
            ("Paste", Key("Ctrl+V", c"paste:")),
            ("Select all", Key("Ctrl+A", c"selectAll:")),
            RULE,
            // `Copy` does this too with nothing selected, and wears its key.
            ("Copy the path", Row("copy-path")),
            ("", Line("copy-name")),
            ("", Line("copy-folder")),
        ],
    ),
    (
        "Search",
        &[
            ("Go to the query", Line("query")),
            ("", Line("grep")),
            RULE,
            ("", Line("add-filter")),
            ("", Line("add-ext")),
            ("", Line("lens")),
            RULE,
            ("", Line("past")),
            RULE,
            ("Only my files", Line("reach")),
        ],
    ),
    (
        "View",
        &[
            ("", Line("sidebar")),
            ("", Line("details")),
            ("", Line("full")),
            ("", Line("play")),
            RULE,
            ("Bigger", Key("Ctrl+=", c"")),
            ("Smaller", Key("Ctrl+-", c"")),
            ("The usual size", Key("Ctrl+0", c"")),
            RULE,
            (
                "Enter full screen",
                System(c"toggleFullScreen:", "Meta+Ctrl+F"),
            ),
        ],
    ),
    (
        "Window",
        &[
            ("Minimize", System(c"performMiniaturize:", "Ctrl+M")),
            ("Zoom the window", System(c"performZoom:", "")),
            RULE,
            ("", Line("tab-next")),
            ("", Line("tab-prev")),
            RULE,
            ("Bring all to front", System(c"arrangeInFront:", "")),
        ],
    ),
    ("Help", &[("Keys and what you can type", Line("keys"))]),
];

/// The words of a line, for the catalogue.
pub(crate) fn words(&(said, does): &Item) -> &'static str {
    match does {
        Line(id) if said.is_empty() => scour_ui::shortcuts::find(id).map_or("", |s| s.msgid),
        _ => said,
    }
}

/// The keys held with a key, as AppKit counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) command: bool,
    pub(crate) option: bool,
    pub(crate) shift: bool,
    pub(crate) control: bool,
}

/// A key of the table as AppKit holds a menu's: the character it types, or
/// the one AppKit keeps for a key that types none, and what is held with it.
pub(crate) fn equivalent(chord: &str) -> Option<(String, Held)> {
    let (control, chord) = match chord.strip_prefix("Meta+") {
        Some(rest) => (true, rest),
        None => (false, chord),
    };
    let (command, option, shift, key) = scour_ui::shortcuts::held_of(chord);
    let held = Held {
        command,
        option,
        shift,
        control,
    };
    let typed = match key {
        "Enter" => '\r',
        "Tab" => '\t',
        "Esc" => '\u{1b}',
        "Space" => ' ',
        "Backspace" => '\u{8}',
        "↑" => '\u{F700}',
        "↓" => '\u{F701}',
        "←" => '\u{F702}',
        "→" => '\u{F703}',
        "Insert" => '\u{F727}',
        "Delete" => '\u{F728}',
        "Home" => '\u{F729}',
        "End" => '\u{F72B}',
        "PgUp" => '\u{F72C}',
        "PgDn" => '\u{F72D}',
        "Menu" => '\u{F735}',
        _ => {
            let mut chars = key.chars();
            match (chars.next(), chars.as_str()) {
                (Some(one), "") => return Some((one.to_lowercase().to_string(), held)),
                (Some('F'), n) => {
                    char::from_u32(0xF703 + n.parse::<u32>().ok().filter(|n| *n <= 35)?)?
                }
                _ => return None,
            }
        }
    };
    Some((typed.to_string(), held))
}

/// The one of a line's keys the bar shows: the first with ⌘, which is where a
/// Mac looks for them, or the first there is.
pub(crate) fn shown(keys: &str) -> &str {
    let mut all = scour_ui::shortcuts::alternatives(keys);
    let first = all.next().unwrap_or("");
    if first.starts_with("Ctrl+") {
        return first;
    }
    all.find(|k| k.starts_with("Ctrl+")).unwrap_or(first)
}

/// Whether a line can be picked now, and whether what it names is on.
pub(crate) fn state(w: &crate::MainWindow, does: Does) -> (bool, bool) {
    use slint::Model;
    let row = || w.get_selected() >= 0 && w.get_rows().row_count() > 0;
    match does {
        Row(_) => (row(), false),
        Line(id) => match id {
            "folder" | "search-here" | "rename" | "trash" | "delete" | "copy-name"
            | "copy-folder" => (row(), false),
            "tab-new" | "tab-close" | "tab-next" | "tab-prev" => (w.get_tabs_on(), false),
            "sidebar" => (true, w.get_rail_shown()),
            "details" => (true, w.get_peeking()),
            "full" => (w.get_peeking(), w.get_peek_full()),
            "play" => (w.get_peeking() && !w.get_peek_media().is_empty(), false),
            "reach" => (true, w.get_own_only()),
            _ => (true, false),
        },
        _ => (true, false),
    }
}

#[cfg(target_os = "macos")]
pub(crate) use bar::{draw, tried};

#[cfg(target_os = "macos")]
mod bar;

#[cfg(test)]
mod tests;
