//! Every key the window and the page answer, in one table, and what the query
//! understands, in another. The settings' Keyboard section draws both, and the
//! menu's printed keys are checked against the first, so a key that is shown
//! is a key that works.
//!
//! The faces differ where a browser keeps a key for itself (`Ctrl+T` opens a
//! browser tab, so the page's tabs are on `Alt`) or where only one of them has
//! the thing at all. A key line holds its alternatives two spaces apart.

use crate::faces::Face;
use std::collections::BTreeMap;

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
    /// What it is called in the settings, and the menu item's id where it is
    /// one of the menu's, so the menu can print the key in force.
    pub id: &'static str,
    /// The window's keys; empty where the window has no such thing.
    pub window: &'static str,
    /// The page's keys; empty where the page has no such thing.
    pub page: &'static str,
    /// What it does, and the catalogue key for it. The menu's own words where
    /// it is one of the menu's items, so the two cannot say it differently.
    pub msgid: &'static str,
    pub group: Group,
    /// A key that cannot be moved: the ones that walk the list or edit the
    /// query, and the families (`Alt+1 … 9`) a single press cannot name.
    pub fixed: bool,
}

impl Shortcut {
    /// This face's keys as they come, empty where it has none.
    pub fn keys(&self, face: Face) -> &'static str {
        match face {
            Face::Page => self.page,
            _ => self.window,
        }
    }
}

const fn both(id: &'static str, keys: &'static str, msgid: &'static str, group: Group) -> Shortcut {
    Shortcut {
        id,
        window: keys,
        page: keys,
        msgid,
        group,
        fixed: false,
    }
}

const fn split(
    id: &'static str,
    window: &'static str,
    page: &'static str,
    msgid: &'static str,
    group: Group,
) -> Shortcut {
    Shortcut {
        id,
        window,
        page,
        msgid,
        group,
        fixed: false,
    }
}

const fn fixed(
    id: &'static str,
    window: &'static str,
    page: &'static str,
    msgid: &'static str,
    group: Group,
) -> Shortcut {
    Shortcut {
        id,
        window,
        page,
        msgid,
        group,
        fixed: true,
    }
}

/// The whole table, in the order it is drawn.
pub const KEYS: &[Shortcut] = &[
    // ---- searching -------------------------------------------------------
    split(
        "query",
        "Ctrl+F  F3  Ctrl+L",
        "Ctrl+F  F3",
        "Back to the query, all of it selected",
        Group::Search,
    ),
    both(
        "lens",
        "Ctrl+Space",
        "What the term under the caret can become",
        Group::Search,
    ),
    fixed(
        "term",
        "Tab",
        "",
        "A new term at the end of the query",
        Group::Search,
    ),
    both("past", "Alt+↓  Ctrl+H", "Past searches", Group::Search),
    both(
        "term-prev",
        "Ctrl+←",
        "The term before, capsule by capsule",
        Group::Search,
    ),
    both("term-next", "Ctrl+→", "The term after", Group::Search),
    both(
        "add-filter",
        "Ctrl+K",
        "Add a filter at the end",
        Group::Search,
    ),
    both("add-ext", "Ctrl+E", "Add an extension", Group::Search),
    both(
        "grep",
        "Ctrl+G  Ctrl+Shift+F",
        "Search inside files",
        Group::Search,
    ),
    // A browser takes F6 to its address bar before the page hears it.
    split(
        "grep-swap",
        "F6  Ctrl+Shift+G",
        "Ctrl+Shift+G",
        "Between the query and the words inside files",
        Group::Search,
    ),
    fixed(
        "escape",
        "Esc",
        "Esc",
        "Close what is open, then drop the selection",
        Group::Search,
    ),
    both("settings", "Ctrl+,", "Settings", Group::Search),
    both("keys", "F1  Ctrl+/", "These keys", Group::Search),
    // ---- the list --------------------------------------------------------
    fixed("step", "↑  ↓", "↑  ↓", "One row up, down", Group::List),
    fixed(
        "screen",
        "PgUp  PgDn",
        "PgUp  PgDn",
        "A screenful up, down",
        Group::List,
    ),
    fixed(
        "ends",
        "Home  End",
        "Home  End",
        "The first row, the last",
        Group::List,
    ),
    fixed(
        "extend",
        "Shift+↑  Shift+↓",
        "Shift+↑  Shift+↓",
        "Select while moving",
        Group::List,
    ),
    fixed(
        "all",
        "Ctrl+A",
        "Ctrl+A",
        "Every row; while typing, press it twice",
        Group::List,
    ),
    fixed(
        "sort",
        "Alt+1 … 9",
        "Alt+1 … 9",
        "Sort by that column; again, the other way",
        Group::List,
    ),
    // ---- what is selected: the menu's own words and ids ------------------
    fixed("open", "Enter", "Enter", "Open", Group::Row),
    both("folder", "Ctrl+Enter", "Open its folder", Group::Row),
    both("search-here", "Alt+→", "Search this folder", Group::Row),
    both("search-up", "Alt+←", "Search one folder up", Group::Row),
    both("rename", "F2", "Rename…", Group::Row),
    both("copy-path", "Ctrl+C", "Copy the path", Group::Row),
    both("copy-name", "Ctrl+Shift+C", "Copy the name", Group::Row),
    both(
        "copy-folder",
        "Ctrl+Alt+C",
        "Copy the folder's path",
        Group::Row,
    ),
    both("trash", "Delete", "Move to trash", Group::Row),
    both("delete", "Shift+Delete", "Delete permanently…", Group::Row),
    both("menu", "Shift+F10  Menu", "Its menu", Group::Row),
    both("csv", "Ctrl+S", "Export the list as CSV…", Group::Row),
    // ---- what is shown ---------------------------------------------------
    both(
        "details",
        "Alt+P  Alt+Enter",
        "The preview panel",
        Group::View,
    ),
    split(
        "full",
        "F11",
        "",
        "The preview over the whole window",
        Group::View,
    ),
    split(
        "play",
        "Ctrl+P",
        "",
        "Play or pause a sound or a video",
        Group::View,
    ),
    both("sidebar", "Ctrl+B", "The sidebar", Group::View),
    fixed(
        "zoom",
        "Ctrl+=  Ctrl+-  Ctrl+0",
        "Ctrl+=  Ctrl+-  Ctrl+0",
        "Bigger, smaller, as it was",
        Group::View,
    ),
    // ---- tabs: a browser keeps Ctrl+T and Ctrl+W for its own --------------
    split("tab-new", "Ctrl+T", "Alt+T", "New tab", Group::Tabs),
    split("tab-close", "Ctrl+W", "Alt+W", "Close the tab", Group::Tabs),
    split(
        "tab-next",
        "Ctrl+Tab  Ctrl+PgDn",
        "Alt+PgDn",
        "Next tab",
        Group::Tabs,
    ),
    split(
        "tab-prev",
        "Ctrl+Shift+Tab  Ctrl+PgUp",
        "Alt+PgUp",
        "Previous tab",
        Group::Tabs,
    ),
    fixed(
        "tab-n",
        "Ctrl+1 … 9",
        "",
        "That tab; 9 is the last",
        Group::Tabs,
    ),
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

/// The sentence above the terms.
pub const TERMS_LEAD: &str = "A word matches the name. Several words mean all of them.";
/// The sentence under them: the one thing on the screen that is not a term.
pub const TERMS_NOTE: &str = "The colour down the left of each row is how long ago it changed: warm for minutes, cold for years.";

/// What the query understands, drawn under the keys and the same way: an
/// example, then what it does. The example is a msgid too where it holds a
/// word (`!word`); the rest go through unchanged.
pub const TERMS: &[Line] = &[
    term("Words and signs", "!word", "leave it out"),
    term("", "\"two words\"", "as written"),
    term("", "*.pdf  rep?rt", "wildcards"),
    term("", "a | b", "either one"),
    term("Field terms", "ext:pdf", "extension"),
    term(
        "",
        "kind:image",
        "image, video, code, doc, archive, folder…",
    ),
    term("", "size:>10mb", "also <, and kb mb gb"),
    term("", "dm:7d", "changed in the last 7 days — h, w, m, y too"),
    term("", "dc:  da:", "created, opened"),
    term("", "under:/home/a", "inside that folder"),
    term("", "parent:/etc", "directly inside this folder, one level"),
    term("", "path:src/api", "the whole path contains this"),
    term("", "folder:  file:", "folders only, files only"),
    term("", "content:invoice", "the file's contents hold this text"),
    term("", "fuzzy:raporr", "give or take a typing mistake"),
    term(
        "",
        "letters:scrgui",
        "those letters in that order: scour-gui",
    ),
];

const fn term(heading: &'static str, keys: &'static str, msgid: &'static str) -> Line {
    Line {
        heading,
        keys,
        msgid,
    }
}

/// What somebody changed on one face: a line's id and the keys it has now,
/// two spaces apart, where empty is no key at all. A line not in it has the
/// table's keys, less any another line was given.
pub type Custom = BTreeMap<String, String>;

/// One line of the screen of keys as it stands on a face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The group's heading on the first line of a group, empty otherwise.
    pub heading: &'static str,
    pub id: &'static str,
    /// The keys in force, two spaces apart; empty when it has none.
    pub keys: String,
    pub msgid: &'static str,
    pub fixed: bool,
    /// Not the table's keys any more: what a reset would undo.
    pub changed: bool,
}

/// The line by its id.
pub fn find(id: &str) -> Option<&'static Shortcut> {
    KEYS.iter().find(|s| s.id == id)
}

/// The keys a line has on a face now.
pub fn effective(face: Face, custom: &Custom, s: &Shortcut) -> String {
    if s.fixed || s.keys(face).is_empty() {
        return s.keys(face).to_string();
    }
    if let Some(keys) = custom.get(s.id) {
        return keys.clone();
    }
    // The table's, less what another line was given: a key is one line's.
    let given: Vec<&str> = KEYS
        .iter()
        .filter(|o| o.id != s.id && !o.fixed)
        .filter_map(|o| custom.get(o.id))
        .flat_map(|k| alternatives(k))
        .collect();
    alternatives(s.keys(face))
        .filter(|k| !given.contains(k))
        .collect::<Vec<_>>()
        .join("  ")
}

/// The screen of keys for a face, in order, as it stands.
pub fn lines(face: Face, custom: &Custom) -> Vec<Row> {
    let mut out = Vec::new();
    for group in Group::ALL {
        let mut first = true;
        for s in KEYS
            .iter()
            .filter(|s| s.group == group && !s.keys(face).is_empty())
        {
            let keys = effective(face, custom, s);
            out.push(Row {
                heading: if first { group.msgid() } else { "" },
                id: s.id,
                changed: keys != s.keys(face),
                keys,
                msgid: s.msgid,
                fixed: s.fixed,
            });
            first = false;
        }
    }
    out
}

/// The line a key belongs to on a face now, among the ones that can move;
/// the fixed ones are each face's own code.
pub fn action(face: Face, custom: &Custom, chord: &str) -> Option<&'static str> {
    KEYS.iter()
        .filter(|s| !s.fixed && !s.keys(face).is_empty())
        .find(|s| alternatives(&effective(face, custom, s)).any(|k| k == chord))
        .map(|s| s.id)
}

/// The key a menu item prints: the one in force where the item is a line of
/// the table, else what the menu says.
pub fn menu_key(face: Face, custom: &Custom, id: &str, printed: &'static str) -> String {
    match find(id) {
        Some(s) if !s.fixed && !s.keys(face).is_empty() => {
            alternatives(&effective(face, custom, s))
                .next()
                .unwrap_or("")
                .to_string()
        }
        _ => printed.to_string(),
    }
}

/// The little tag over a thing while Ctrl or Alt is held: what is left to
/// press of the line's first key that holds that modifier and not the other,
/// `Shift` written `⇧`; empty when no key of the line starts so. `held` is
/// `ctrl` or `alt`.
pub fn tip(face: Face, custom: &Custom, id: &str, held: &str) -> String {
    let Some(s) = find(id) else {
        return String::new();
    };
    let (want, not) = match held {
        "ctrl" => ("Ctrl+", "Alt+"),
        "alt" => ("Alt+", "Ctrl+"),
        _ => return String::new(),
    };
    alternatives(&effective(face, custom, s))
        .find_map(|k| {
            let rest = k.strip_prefix(want)?;
            (!rest.starts_with(not)).then(|| rest.replace("Shift+", "⇧"))
        })
        .unwrap_or_default()
}

/// A key's name, the way the table writes it: `Ctrl`, `Alt`, `Shift` in that
/// order, then the key. A letter is upper case; a sign is the sign itself,
/// and the Shift that made it is not said (`Ctrl+/`, on any layout).
pub fn chord(ctrl: bool, alt: bool, shift: bool, key: &str) -> String {
    let sign = key.chars().count() == 1 && !key.chars().all(char::is_alphabetic);
    let key = if key.chars().count() == 1 {
        key.to_uppercase()
    } else {
        key.to_string()
    };
    let mut out = String::new();
    if ctrl {
        out.push_str("Ctrl+");
    }
    if alt {
        out.push_str("Alt+");
    }
    if shift && !sign {
        out.push_str("Shift+");
    }
    out.push_str(&key);
    out
}

/// Why a key cannot be given to a line on a face, as a msgid; `None` when it
/// can. What is left: a key with Ctrl or Alt, or a function key, that nothing
/// fixed and nothing the face's host keeps already answers.
pub fn refuse(face: Face, chord: &str) -> Option<&'static str> {
    let (mods, key) = match chord.rfind('+') {
        // `Ctrl++`: the key is the last sign, not the empty after it.
        Some(i) if i + 1 == chord.len() => (&chord[..i.saturating_sub(1)], "+"),
        Some(i) => (&chord[..i], &chord[i + 1..]),
        None => ("", chord),
    };
    let held = mods.contains("Ctrl") || mods.contains("Alt");
    let alone = key.starts_with('F') && key[1..].parse::<u8>().is_ok()
        || matches!(key, "Delete" | "Insert" | "Menu");
    if !held && !alone {
        return Some("That key types or moves in the query; hold Ctrl or Alt with it");
    }
    let kept = KEYS
        .iter()
        .filter(|s| s.fixed)
        .flat_map(|s| alternatives(s.keys(face)))
        .any(|k| k == chord);
    let family = |m: &str| {
        mods == m && key.len() == 1 && key.chars().all(|c| c.is_ascii_digit() && c != '0')
    };
    let editing = matches!(
        chord,
        "Ctrl+V" | "Ctrl+X" | "Ctrl+Z" | "Ctrl+Y" | "Ctrl+Shift+Z" | "Ctrl++"
    );
    if kept || family("Alt") || family("Ctrl") || editing {
        return Some("That key is kept for something that cannot move");
    }
    // What a browser does with a key before the page hears of it.
    if face == Face::Page
        && matches!(
            chord,
            "Ctrl+T"
                | "Ctrl+W"
                | "Ctrl+N"
                | "Ctrl+Q"
                | "Ctrl+R"
                | "Ctrl+Shift+T"
                | "Ctrl+Shift+N"
                | "Ctrl+Shift+W"
                | "Ctrl+Shift+I"
                | "Ctrl+Shift+J"
                | "Ctrl+Tab"
                | "Ctrl+Shift+Tab"
                | "Ctrl+PgUp"
                | "Ctrl+PgDn"
                | "F5"
                | "F11"
                | "F12"
                | "Alt+F4"
        )
    {
        return Some("The browser keeps that key for itself");
    }
    None
}

/// Give a line one key, in place of the ones it had. A line that had it
/// gives it up, and is returned so the face can say so. The error is a msgid.
pub fn bind(
    face: Face,
    custom: &mut Custom,
    id: &str,
    chord: &str,
) -> Result<Option<&'static Shortcut>, &'static str> {
    let s = find(id)
        .filter(|s| !s.fixed && !s.keys(face).is_empty())
        .ok_or("That line cannot be changed")?;
    if let Some(why) = refuse(face, chord) {
        return Err(why);
    }
    let took = action(face, custom, chord)
        .filter(|other| *other != s.id)
        .and_then(find);
    if let Some(other) = took {
        let left: Vec<String> = alternatives(&effective(face, custom, other))
            .filter(|k| *k != chord)
            .map(str::to_string)
            .collect();
        custom.insert(other.id.to_string(), left.join("  "));
        tidy(face, custom, other);
    }
    custom.insert(s.id.to_string(), chord.to_string());
    tidy(face, custom, s);
    Ok(took)
}

/// Back to the table's keys, less any another line was given since.
pub fn reset(custom: &mut Custom, id: &str) {
    custom.remove(id);
}

/// A line whose keys came back round to the table's is not changed.
fn tidy(face: Face, custom: &mut Custom, s: &Shortcut) {
    if custom.get(s.id).is_some_and(|k| k == s.keys(face)) {
        custom.remove(s.id);
    }
}

// ---- the key that opens Scour from anywhere --------------------------------

/// Why a key cannot open Scour from anywhere: on its own it types.
pub const GIVEN_ALONE: &str = "A key alone types everywhere; hold Super, Ctrl or Alt with it";
/// `{key}`: a key nearly every program has, which the desktop would take from all.
pub const GIVEN_EVERYWHERE: &str =
    "{key} is used by nearly every program; as the key that opens Scour, no program would get it";
/// `{key}`, `{what}`: a key Scour itself answers, which the desktop would take first.
pub const GIVEN_INSIDE: &str =
    "Inside Scour {key} is “{what}”; as the key that opens Scour, it would not do that";
/// Under the field while it waits: a key the desktop holds never arrives.
pub const GIVEN_UNSEEN: &str =
    "A key the desktop already uses does not reach this field: the desktop acts on it instead";
/// `{key}`, `{name}`: another of the desktop's keys that already opens Scour.
pub const GIVEN_OTHER: &str = "Scour also opens with {key} (“{name}” on the desktop)";
/// The empty field.
pub const GIVEN_CLICK: &str = "Click here, then press the key";

/// What a key given to the desktop, to open Scour from anywhere, would cost.
#[derive(Debug, Default)]
pub struct Given {
    /// Why it cannot be that key at all, a msgid.
    pub refused: Option<&'static str>,
    /// Nearly every program has it, and the desktop would take it from all.
    pub everywhere: bool,
    /// The line of Scour's own that has it on this face, as the keys stand.
    pub inside: Option<&'static Shortcut>,
}

/// `key` as the table names it: `C`, `F2`, `Space`, `↓`, `"`. Super is what
/// no key of Scour's own holds, so a key with it costs nothing inside.
pub fn given(
    face: Face,
    custom: &Custom,
    sup: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: &str,
) -> Given {
    let function = key.starts_with('F') && key[1..].parse::<u8>().is_ok();
    let alone = function || matches!(key, "Print" | "Pause" | "Menu" | "Insert");
    if !sup && !ctrl && !alt && !alone {
        return Given {
            refused: Some(GIVEN_ALONE),
            ..Given::default()
        };
    }
    if sup {
        return Given::default();
    }
    let chord = chord(ctrl, alt, shift, key);
    let letter = key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
    let everywhere =
        ctrl && !alt && !shift && letter && "ACFNOPQRSTVWXYZ".contains(&key.to_uppercase());
    let inside = lines(face, custom)
        .iter()
        .find(|r| alternatives(&r.keys).any(|k| k == chord))
        .and_then(|r| find(r.id));
    Given {
        refused: None,
        everywhere,
        inside,
    }
}

/// The desktop's key as the table writes keys: `Super+F`, `Ctrl+Alt+S`.
/// `key` is in the desktop key's spelling.
pub fn desktop_label(sup: bool, ctrl: bool, alt: bool, shift: bool, key: &str) -> String {
    let rest = chord(ctrl, alt, shift, &from_desktop(key));
    if sup { format!("Super+{rest}") } else { rest }
}

/// A key of the table in the desktop key's spelling (`scour-hotkey`'s),
/// which reads every name here but the arrows.
pub fn to_desktop(key: &str) -> &str {
    match key {
        "↑" => "up",
        "↓" => "down",
        "←" => "left",
        "→" => "right",
        other => other,
    }
}

/// The desktop key's spelling of a key, as the table names it.
pub fn from_desktop(key: &str) -> String {
    let named = match key {
        "space" => "Space",
        "return" => "Enter",
        "escape" => "Esc",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        "delete" => "Delete",
        "insert" => "Insert",
        "backspace" => "Backspace",
        "tab" => "Tab",
        "home" => "Home",
        "end" => "End",
        "menu" => "Menu",
        "print" => "Print",
        "pause" => "Pause",
        other if other.chars().count() == 1 => return other.to_uppercase(),
        other => other,
    };
    named.to_string()
}

#[cfg(test)]
mod tests;
