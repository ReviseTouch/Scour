//! GNOME: one custom keybinding named Scour, through `gsettings`.

use std::path::Path;
use std::process::Command;

use crate::hotkey::Error;
use crate::key::Key;

pub(crate) const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
/// Our own entry; the installer wrote the same path, so the two agree.
const PATH: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/scour/";

/// The extension in `platform/gnome`, which raises an open window for the key.
pub(crate) const EXTENSION: &str = "scour@scour.local";
const SHELL: &str = "org.gnome.shell";

fn entry() -> String {
    format!("{SCHEMA}.custom-keybinding:{PATH}")
}

/// The binding of our entry, if the entry is in the list and has one.
pub(crate) fn current(gsettings: &Path) -> Result<Option<Key>, Error> {
    let list = run(gsettings, &["get", SCHEMA, "custom-keybindings"])?;
    if !parse_list(&list).iter().any(|p| p == PATH) {
        return Ok(None);
    }
    let binding = unquote(&run(gsettings, &["get", &entry(), "binding"])?);
    if binding.is_empty() {
        return Ok(None);
    }
    Key::from_gnome(&binding)
        .map(Some)
        .ok_or(Error::Unreadable(binding))
}

/// The other custom keybindings that run Scour, somebody's own or an older
/// installer's: their names and keys. One that cannot be read is passed over.
pub(crate) fn others(gsettings: &Path) -> Result<Vec<(String, Key)>, Error> {
    let list = run(gsettings, &["get", SCHEMA, "custom-keybindings"])?;
    let mut found = Vec::new();
    for path in parse_list(&list).into_iter().filter(|p| p != PATH) {
        let e = format!("{SCHEMA}.custom-keybinding:{path}");
        let read = |field: &str| run(gsettings, &["get", &e, field]).map(|v| unquote(&v));
        let Ok(command) = read("command") else {
            continue;
        };
        if !runs_scour(&command) {
            continue;
        }
        let Some(key) = read("binding").ok().and_then(|b| Key::from_gnome(&b)) else {
            continue;
        };
        found.push((read("name").unwrap_or_default(), key));
    }
    Ok(found)
}

/// A command that starts one of Scour's programs.
pub(crate) fn runs_scour(command: &str) -> bool {
    command.split_whitespace().any(|word| {
        let word = word.trim_matches(|c| c == '\'' || c == '"');
        let base = word.rsplit('/').next().unwrap_or(word);
        base == "scour" || base.starts_with("scour-") || word.contains("com.revisetouch.Scour")
    })
}

/// Write the entry and make sure the list names it.
pub(crate) fn bind(gsettings: &Path, key: &Key, command: &str) -> Result<(), Error> {
    let e = entry();
    run(gsettings, &["set", &e, "name", "Scour"])?;
    run(gsettings, &["set", &e, "command", command])?;
    run(gsettings, &["set", &e, "binding", &key.gnome()])?;
    let mut paths = parse_list(&run(gsettings, &["get", SCHEMA, "custom-keybindings"])?);
    if !paths.iter().any(|p| p == PATH) {
        paths.push(PATH.to_owned());
        run(
            gsettings,
            &["set", SCHEMA, "custom-keybindings", &format_list(&paths)],
        )?;
    }
    Ok(())
}

/// Turn the extension on, unless somebody turned it off. A shell that has
/// already found it starts it now, one that has not at the next login.
pub(crate) fn enable_extension(gsettings: &Path) -> Result<(), Error> {
    let off = parse_list(&run(gsettings, &["get", SHELL, "disabled-extensions"])?);
    if off.iter().any(|u| u == EXTENSION) {
        return Ok(());
    }
    let mut on = parse_list(&run(gsettings, &["get", SHELL, "enabled-extensions"])?);
    if !on.iter().any(|u| u == EXTENSION) {
        on.push(EXTENSION.to_owned());
        run(
            gsettings,
            &["set", SHELL, "enabled-extensions", &format_list(&on)],
        )?;
    }
    Ok(())
}

/// Take the entry out of the list and reset its keys.
pub(crate) fn clear(gsettings: &Path) -> Result<(), Error> {
    let mut paths = parse_list(&run(gsettings, &["get", SCHEMA, "custom-keybindings"])?);
    if paths.iter().any(|p| p == PATH) {
        paths.retain(|p| p != PATH);
        run(
            gsettings,
            &["set", SCHEMA, "custom-keybindings", &format_list(&paths)],
        )?;
    }
    run(gsettings, &["reset-recursively", &entry()])?;
    Ok(())
}

pub(crate) fn run(gsettings: &Path, args: &[&str]) -> Result<String, Error> {
    let out = Command::new(gsettings)
        .args(args)
        .output()
        .map_err(|e| Error::Tool(format!("{}: {e}", gsettings.display())))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(Error::Tool(format!("gsettings {}: {err}", args.join(" "))));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// `['/a/', '/b/']` or `@as []` to the paths.
pub(crate) fn parse_list(s: &str) -> Vec<String> {
    let s = s.trim().trim_start_matches("@as").trim();
    let inner = s.trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(|p| p.trim().trim_matches('\'').trim_matches('"').to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}

pub(crate) fn format_list(paths: &[String]) -> String {
    if paths.is_empty() {
        return "@as []".to_owned();
    }
    let quoted: Vec<String> = paths.iter().map(|p| format!("'{p}'")).collect();
    format!("[{}]", quoted.join(", "))
}

/// `'<Super>f'` to `<Super>f`.
pub(crate) fn unquote(s: &str) -> String {
    s.trim().trim_matches('\'').trim_matches('"').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads_both_ways() {
        assert!(parse_list("@as []").is_empty());
        assert!(parse_list("[]").is_empty());
        let two = parse_list("['/org/a/', '/org/b/']");
        assert_eq!(two, vec!["/org/a/", "/org/b/"]);
        assert_eq!(format_list(&two), "['/org/a/', '/org/b/']");
        assert_eq!(format_list(&[]), "@as []");
    }

    #[test]
    fn a_command_that_starts_scour_is_known_by_its_program() {
        assert!(runs_scour("/home/a/.local/bin/scour-open"));
        assert!(runs_scour("scour-gui"));
        assert!(runs_scour("flatpak run com.revisetouch.Scour"));
        assert!(!runs_scour("/home/a/.local/bin/ekran-kapat"));
        assert!(!runs_scour("flatpak run it.mijorus.smile"));
        assert!(!runs_scour("scourge"));
    }
}
