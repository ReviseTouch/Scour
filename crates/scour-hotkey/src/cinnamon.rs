//! Cinnamon and MATE: GNOME's way of keeping a custom keybinding, each under
//! a schema of its own, through `gsettings`.

use std::path::Path;

use crate::gnome::{format_list, parse_list, run, unquote};
use crate::hotkey::Error;
use crate::key::Key;

const LIST: &str = "org.cinnamon.desktop.keybindings";
const NAME: &str = "scour";
const ENTRY: &str = "org.cinnamon.desktop.keybindings.custom-keybinding:/org/cinnamon/desktop/keybindings/custom-keybindings/scour/";

pub(crate) fn current(gsettings: &Path) -> Result<Option<Key>, Error> {
    if !parse_list(&run(gsettings, &["get", LIST, "custom-list"])?)
        .iter()
        .any(|n| n == NAME)
    {
        return Ok(None);
    }
    // Cinnamon keeps several keys for one command; the first is the one shown.
    let Some(first) = parse_list(&run(gsettings, &["get", ENTRY, "binding"])?)
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    Key::from_gnome(&first)
        .map(Some)
        .ok_or(Error::Unreadable(first))
}

pub(crate) fn bind(gsettings: &Path, key: &Key, command: &str) -> Result<(), Error> {
    run(gsettings, &["set", ENTRY, "name", "Scour"])?;
    run(gsettings, &["set", ENTRY, "command", command])?;
    run(
        gsettings,
        &["set", ENTRY, "binding", &format_list(&[key.gnome()])],
    )?;
    let mut names = parse_list(&run(gsettings, &["get", LIST, "custom-list"])?);
    if !names.iter().any(|n| n == NAME) {
        names.push(NAME.to_owned());
        run(
            gsettings,
            &["set", LIST, "custom-list", &format_list(&names)],
        )?;
    }
    Ok(())
}

pub(crate) fn clear(gsettings: &Path) -> Result<(), Error> {
    let mut names = parse_list(&run(gsettings, &["get", LIST, "custom-list"])?);
    if names.iter().any(|n| n == NAME) {
        names.retain(|n| n != NAME);
        run(
            gsettings,
            &["set", LIST, "custom-list", &format_list(&names)],
        )?;
    }
    run(gsettings, &["reset-recursively", ENTRY])?;
    Ok(())
}

/// MATE needs no list: its settings daemon takes every entry it finds under
/// the keybindings path.
pub(crate) mod mate {
    use super::*;

    const ENTRY: &str = "org.mate.control-center.keybinding:/org/mate/desktop/keybindings/scour/";

    pub(crate) fn current(gsettings: &Path) -> Result<Option<Key>, Error> {
        let binding = unquote(&run(gsettings, &["get", ENTRY, "binding"])?);
        if binding.is_empty() {
            return Ok(None);
        }
        Key::from_gnome(&binding)
            .map(Some)
            .ok_or(Error::Unreadable(binding))
    }

    pub(crate) fn bind(gsettings: &Path, key: &Key, command: &str) -> Result<(), Error> {
        run(gsettings, &["set", ENTRY, "name", "Scour"])?;
        run(gsettings, &["set", ENTRY, "action", command])?;
        // MATE's own entries say Mod4 for the Super key.
        let binding = key.gnome().replace("<Super>", "<Mod4>");
        run(gsettings, &["set", ENTRY, "binding", &binding])?;
        Ok(())
    }

    pub(crate) fn clear(gsettings: &Path) -> Result<(), Error> {
        run(gsettings, &["reset-recursively", ENTRY])?;
        Ok(())
    }
}
