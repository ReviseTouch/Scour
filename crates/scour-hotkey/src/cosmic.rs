//! COSMIC: one entry of its custom shortcuts, a RON map in a file the
//! compositor watches.
//!
//! `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom` is
//! `{ (modifiers: [Super], key: "f"): Spawn("command"), … }`. The Settings
//! application writes the same file, spread over more lines, so every entry
//! that is not Scour's is carried through as it was found.

use std::path::Path;

use crate::gnome::runs_scour;
use crate::hotkey::Error;
use crate::key::{Key, Modifier};

/// Under the configuration directory.
pub(crate) const FILE: &str = "cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom";

/// The key of the entry that runs `command`.
pub(crate) fn current(file: &Path, command: &str) -> Result<Option<Key>, Error> {
    Ok(read(file)?
        .iter()
        .filter(|e| ours(e, command))
        .find_map(|e| binding(e)))
}

/// The other entries that start one of Scour's programs. COSMIC gives a
/// shortcut no name, so each is known by its command.
pub(crate) fn others(file: &Path, command: &str) -> Result<Vec<(String, Key)>, Error> {
    Ok(read(file)?
        .iter()
        .filter(|e| !ours(e, command))
        .filter_map(|e| {
            let spawned = spawned(e).filter(|c| runs_scour(c))?;
            Some((spawned, binding(e)?))
        })
        .collect())
}

pub(crate) fn bind(file: &Path, key: &Key, command: &str) -> Result<(), Error> {
    let mut entries = read(file)?;
    entries.retain(|e| !ours(e, command));
    let mods: Vec<&str> = key
        .modifiers()
        .iter()
        .map(|m| match m {
            Modifier::Super => "Super",
            Modifier::Ctrl => "Ctrl",
            Modifier::Alt => "Alt",
            Modifier::Shift => "Shift",
        })
        .collect();
    entries.push(format!(
        "(modifiers: [{}], key: \"{}\"): Spawn(\"{}\")",
        mods.join(", "),
        key.keysym(),
        command.replace('\\', "\\\\").replace('"', "\\\"")
    ));
    write(file, &entries)
}

pub(crate) fn clear(file: &Path, command: &str) -> Result<(), Error> {
    let mut entries = read(file)?;
    let before = entries.len();
    entries.retain(|e| !ours(e, command));
    if entries.len() == before {
        return Ok(());
    }
    write(file, &entries)
}

/// The entries, each as written. No file is no entries; a file that is not a
/// map is left alone rather than written over.
fn read(file: &Path) -> Result<Vec<String>, Error> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::Tool(format!("{}: {e}", file.display()))),
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    entries(&text).ok_or_else(|| Error::Unreadable(file.display().to_string()))
}

fn write(file: &Path, entries: &[String]) -> Result<(), Error> {
    let mut text = String::from("{\n");
    for e in entries {
        text.push_str("    ");
        text.push_str(e);
        text.push_str(",\n");
    }
    text.push_str("}\n");
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Written beside and moved over: the compositor reads the file the moment
    // it changes, and must not find half of one.
    let beside = file.with_extension("scour-new");
    std::fs::write(&beside, text)
        .and_then(|()| std::fs::rename(&beside, file))
        .map_err(|e| Error::Tool(format!("{}: {e}", file.display())))
}

/// Split the map at the commas that are not inside a bracket or a string.
fn entries(text: &str) -> Option<Vec<String>> {
    let open = text.find('{')?;
    let close = text.rfind('}')?;
    let inner = text.get(open + 1..close)?;
    let mut found = Vec::new();
    let mut start = 0;
    for at in bare(inner, ',') {
        found.push(inner[start..at].trim().to_owned());
        start = at + 1;
    }
    found.push(inner[start..].trim().to_owned());
    found.retain(|e| !e.is_empty());
    Some(found)
}

/// Where `wanted` stands outside every bracket and every string.
fn bare(text: &str, wanted: char) -> Vec<usize> {
    let mut at = Vec::new();
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if quoted {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if c == wanted && depth == 0 => at.push(i),
            _ => {}
        }
    }
    at
}

/// The two sides of `binding: action`.
fn sides(entry: &str) -> Option<(&str, &str)> {
    let colon = *bare(entry, ':').first()?;
    Some((entry[..colon].trim(), entry[colon + 1..].trim()))
}

/// The command of a `Spawn("…")`.
fn spawned(entry: &str) -> Option<String> {
    let (_, action) = sides(entry)?;
    string(
        action
            .strip_prefix("Spawn")?
            .trim_start()
            .strip_prefix('(')?,
    )
}

/// Scour's own entry: the one that runs this command, or the launcher from
/// another place it was once installed to.
fn ours(entry: &str, command: &str) -> bool {
    spawned(entry).is_some_and(|c| {
        let program = c.split_whitespace().next().unwrap_or("");
        c == command || program.rsplit('/').next() == Some("scour-open")
    })
}

fn binding(entry: &str) -> Option<Key> {
    let (binding, _) = sides(entry)?;
    let list = binding.split_once("modifiers")?.1;
    let list = list.get(list.find('[')? + 1..list.find(']')?)?;
    let mut mods = Vec::new();
    for m in list.split(',').map(str::trim).filter(|m| !m.is_empty()) {
        mods.push(match m {
            "Super" => Modifier::Super,
            "Ctrl" => Modifier::Ctrl,
            "Alt" => Modifier::Alt,
            "Shift" => Modifier::Shift,
            _ => return None,
        });
    }
    // `key:` and not `keycode:`; the value may be wrapped in `Some(…)`.
    let after = binding.split("key:").nth(1)?;
    Key::from_keysym(&mods, &string(after.get(after.find('"')?..)?)?)
}

/// The string literal `text` starts with, its escapes undone.
fn string(text: &str) -> Option<String> {
    let mut chars = text.trim_start().strip_prefix('"')?.chars();
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the Settings application writes it.
    const SPREAD: &str = r#"{
    (
        modifiers: [
            Super,
            Shift,
        ],
        key: "e",
    ): Spawn("nautilus --new-window"),
    (modifiers: [Ctrl], key: "quotedbl"): Spawn("/home/a/.local/bin/scour-open"),
    (modifiers: [], key: "Print"): Spawn("sh -c \"grim, then: done\""),
}"#;

    #[test]
    fn an_entry_is_read_whichever_way_it_was_laid_out() {
        let all = entries(SPREAD).expect("a map");
        assert_eq!(all.len(), 3);
        assert_eq!(spawned(&all[0]).as_deref(), Some("nautilus --new-window"));
        assert_eq!(binding(&all[0]), Key::parse("super+shift+e").ok());
        assert_eq!(binding(&all[1]), Key::parse("ctrl+\"").ok());
        // A comma and a colon inside a string split nothing.
        assert_eq!(
            spawned(&all[2]).as_deref(),
            Some("sh -c \"grim, then: done\"")
        );
        assert_eq!(binding(&all[2]), Key::parse("print").ok());
    }

    #[test]
    fn what_is_not_a_map_is_not_read_as_an_empty_one() {
        assert_eq!(entries("not ron"), None);
        assert_eq!(entries("{}"), Some(Vec::new()));
    }
}
