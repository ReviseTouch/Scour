//! Which programs claim a kind of file: the desktop's entries and its
//! `mimeapps.list`, earlier directories winning.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// One program that will take this kind of file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opener {
    /// The desktop entry's file name — `org.gnome.gedit.desktop`. Stable, and
    /// what a face sends back when one is picked.
    pub id: String,
    /// What to show a person, in their language where the entry has one.
    pub name: String,
    /// The `Exec=` line, field codes and all. Use [`launch`]: the codes have to
    /// come out first.
    pub exec: String,
    /// Somebody chose this one for this type.
    pub preferred: bool,
}

/// Every program that claims this MIME type, the chosen one first. Read from disk
/// each time: this is asked once per menu, never per row.
pub fn openers(mime: &str) -> Vec<Opener> {
    let entries = desktop_entries();
    let (default, added) = associations(mime);

    let mut out: Vec<Opener> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    // Chosen first, in the order the file lists them.
    for id in default.iter().chain(added.iter()) {
        if seen.contains(id) {
            continue;
        }
        if let Some(entry) = entries.get(id) {
            seen.push(id.clone());
            out.push(Opener {
                id: id.clone(),
                name: entry.name.clone(),
                exec: entry.exec.clone(),
                preferred: default.contains(id),
            });
        }
    }

    // Then everything claiming the type, by name so the menu does not reshuffle.
    let mut rest: Vec<&DesktopEntry> = entries
        .values()
        .filter(|e| !seen.contains(&e.id) && e.takes(mime))
        .collect();
    rest.sort_by_cached_key(|a| a.name.to_lowercase());
    for entry in rest {
        out.push(Opener {
            id: entry.id.clone(),
            name: entry.name.clone(),
            exec: entry.exec.clone(),
            preferred: false,
        });
    }
    out
}

/// One desktop entry, as the menu of programs and the list of applications
/// both read it: one reader for one table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    /// The file's name, `org.gnome.gedit.desktop`: what the desktop keys it by.
    pub id: String,
    /// Where it was read from.
    pub path: PathBuf,
    /// `Name`, in the reader's language where the entry has one.
    pub name: String,
    /// `Name` as written, untranslated: what a person who learnt the program
    /// in English types.
    pub english: String,
    /// `GenericName`, translated: "Web Browser".
    pub generic: String,
    /// `Keywords`, translated and untranslated together.
    pub keywords: Vec<String>,
    /// `Icon`: a name from the icon theme, or a path.
    pub icon: String,
    /// The `Exec=` line, field codes and all.
    pub exec: String,
    /// `Terminal=true`: it has no window of its own.
    pub terminal: bool,
    /// `OnlyShowIn` and `NotShowIn`, the desktops it is meant for or not.
    pub only_in: Vec<String>,
    pub not_in: Vec<String>,
    /// `[Desktop Action …]` groups: a name and an `Exec=` each.
    pub actions: Vec<(String, String)>,
    pub mimes: Vec<String>,
}

impl DesktopEntry {
    fn takes(&self, mime: &str) -> bool {
        self.mimes.iter().any(|m| m == mime)
    }
}

/// Every usable desktop entry on this machine. Earlier directories win, so a
/// home entry replaces the packaged one of the same name; `NoDisplay`,
/// `Hidden` and a `TryExec` that is not there are left out.
pub fn entries() -> Vec<DesktopEntry> {
    desktop_entries().into_values().collect()
}

/// The folders desktop entries are read from, in the order they win: what a
/// list of applications watches to know when to read again.
pub fn entry_dirs() -> Vec<PathBuf> {
    data_dirs()
        .into_iter()
        .map(|d| d.join("applications"))
        .collect()
}

/// Every usable desktop entry on this machine, keyed by file name.
fn desktop_entries() -> BTreeMap<String, DesktopEntry> {
    let mut out: BTreeMap<String, DesktopEntry> = BTreeMap::new();
    let lang = language();
    for apps in entry_dirs() {
        let Ok(listing) = std::fs::read_dir(&apps) else {
            continue;
        };
        for item in listing.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".desktop") || out.contains_key(&name) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(item.path()) else {
                continue;
            };
            // A hidden entry still claims its name: it is how a home entry
            // takes a packaged one away.
            match parse_entry(&text, &name, &lang) {
                // An empty `Exec`, or a `TryExec` that is not there.
                Some(mut entry) if !entry.exec.is_empty() => {
                    entry.path = item.path();
                    out.insert(name, entry);
                }
                Some(_) => {
                    out.insert(name, DesktopEntry::default());
                }
                None => {
                    out.insert(name, DesktopEntry::default());
                }
            }
        }
    }
    out.retain(|_, e| !e.id.is_empty());
    out
}

/// One entry's text read as the specification lays it out. `None` when it is
/// hidden from menus; `lang` is the two letters `Name[tr]` is chosen by.
pub(crate) fn parse_entry(text: &str, id: &str, lang: &str) -> Option<DesktopEntry> {
    let mut e = DesktopEntry {
        id: id.to_owned(),
        ..DesktopEntry::default()
    };
    let mut generic_local: Option<String> = None;
    let mut keywords_local: Vec<String> = Vec::new();
    let mut try_exec = String::new();
    let mut group = String::new();
    // The action being read, and the actions the entry lists, in its order.
    let mut action: Option<(String, String, String)> = None;
    let mut listed: Vec<String> = Vec::new();
    let mut found: Vec<(String, String, String)> = Vec::new();
    let ours = |tag: &str| tag == lang || tag.split('_').next() == Some(lang);
    let list = |v: &str| -> Vec<String> {
        v.split(';')
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if let Some(a) = action.take() {
                found.push(a);
            }
            group = line.to_owned();
            if let Some(name) = line
                .strip_prefix("[Desktop Action ")
                .and_then(|l| l.strip_suffix(']'))
            {
                action = Some((name.to_owned(), String::new(), String::new()));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if let Some((_, name, exec)) = action.as_mut() {
            match key {
                "Name" if name.is_empty() => *name = value.to_owned(),
                "Exec" => *exec = value.to_owned(),
                _ => {
                    if let Some(tag) = key.strip_prefix("Name[").and_then(|k| k.strip_suffix(']'))
                        && ours(tag)
                    {
                        *name = value.to_owned();
                    }
                }
            }
            continue;
        }
        if group != "[Desktop Entry]" {
            continue;
        }
        match key {
            "Name" => e.english = value.to_owned(),
            "GenericName" if generic_local.is_none() => e.generic = value.to_owned(),
            "Keywords" => e.keywords.extend(list(value)),
            "Icon" => e.icon = value.to_owned(),
            "Exec" => e.exec = value.to_owned(),
            "TryExec" => try_exec = value.to_owned(),
            "Terminal" => e.terminal = value == "true",
            "OnlyShowIn" => e.only_in = list(value),
            "NotShowIn" => e.not_in = list(value),
            "Actions" => listed = list(value),
            "MimeType" => e.mimes = list(value),
            "NoDisplay" | "Hidden" if value == "true" => return None,
            "Type" if value != "Application" => return None,
            _ => {
                let Some((base, tag)) = key
                    .split_once('[')
                    .and_then(|(b, t)| t.strip_suffix(']').map(|t| (b, t)))
                else {
                    continue;
                };
                if !ours(tag) {
                    continue;
                }
                match base {
                    "Name" => e.name = value.to_owned(),
                    "GenericName" => generic_local = Some(value.to_owned()),
                    "Keywords" => keywords_local.extend(list(value)),
                    _ => {}
                }
            }
        }
    }
    if let Some(a) = action.take() {
        found.push(a);
    }
    if e.name.is_empty() {
        e.name = e.english.clone();
    }
    if let Some(g) = generic_local {
        e.generic = g;
    }
    keywords_local.append(&mut e.keywords);
    e.keywords = keywords_local;
    e.actions = listed
        .iter()
        .filter_map(|id| found.iter().find(|(a, _, _)| a == id))
        .filter(|(_, name, exec)| !name.is_empty() && !exec.is_empty())
        .map(|(_, name, exec)| (name.clone(), exec.clone()))
        .collect();
    if !try_exec.is_empty() && !runnable(&try_exec) {
        e.exec.clear();
    }
    Some(e)
}

/// What `mimeapps.list` says: the chosen ones, and the added ones.
fn associations(mime: &str) -> (Vec<String>, Vec<String>) {
    let mut default: Vec<String> = Vec::new();
    let mut added: Vec<String> = Vec::new();

    for at in mimeapps_files() {
        let Ok(text) = std::fs::read_to_string(&at) else {
            continue;
        };
        let mut section = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.to_owned();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() != mime {
                continue;
            }
            let ids = value
                .split(';')
                .filter(|v| !v.is_empty())
                .map(str::to_owned);
            match section.as_str() {
                "[Default Applications]" => default.extend(ids),
                "[Added Associations]" => added.extend(ids),
                _ => {}
            }
        }
    }
    (default, added)
}

/// The files that carry associations, in the order they win.
fn mimeapps_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = config_home() {
        out.push(home.join("mimeapps.list"));
    }
    for dir in config_dirs() {
        out.push(dir.join("mimeapps.list"));
    }
    for dir in data_dirs() {
        out.push(dir.join("applications/mimeapps.list"));
    }
    out
}

fn data_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(v) => out.push(PathBuf::from(v)),
        None => {
            if let Some(home) = std::env::var_os("HOME") {
                out.push(PathBuf::from(home).join(".local/share"));
            }
        }
    }
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    out.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    out
}

fn config_home() -> Option<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(v) => Some(PathBuf::from(v)),
        None => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")),
    }
}

fn config_dirs() -> Vec<PathBuf> {
    std::env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into())
        .split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// The two letters of the language, for `Name[tr]`.
fn language() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(key)
            && !v.is_empty()
            && v != "C"
            && v != "POSIX"
        {
            return v
                .split(['.', '@'])
                .next()
                .unwrap_or("en")
                .split('_')
                .next()
                .unwrap_or("en")
                .to_owned();
        }
    }
    "en".into()
}

/// Is this on the path, or an executable file where it points?
fn runnable(program: &str) -> bool {
    if program.contains('/') {
        return std::fs::metadata(program)
            .map(|m| m.is_file())
            .unwrap_or(false);
    }
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|d| {
                std::fs::metadata(d.join(program))
                    .map(|m| m.is_file())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}
