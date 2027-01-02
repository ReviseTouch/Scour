//! Hyprland, as configured by `hyprland.conf`: a `bind` line in a file of
//! Scour's own, which the configuration sources.
//!
//! Since 0.55 Hyprland is configured in Lua (`hyprland.lua`) and reads the
//! old file only when there is no new one. A Lua configuration is a program;
//! nothing here writes into one, and there the key is bound by hand.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::hotkey::{Applies, Error};
use crate::key::{Key, Modifier};

fn own(home: &Path) -> PathBuf {
    home.join("hypr/scour.conf")
}

fn main(home: &Path) -> PathBuf {
    home.join("hypr/hyprland.conf")
}

/// Is this a configuration a line can be added to?
pub(crate) fn writable(home: &Path) -> bool {
    main(home).is_file() && !home.join("hypr/hyprland.lua").exists()
}

const NOTE: &str = "# Scour's key. Written by Scour; its settings change it.\n";

pub(crate) fn current(home: &Path) -> Result<Option<Key>, Error> {
    let own = own(home);
    let text = match std::fs::read_to_string(&own) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::Tool(format!("{}: {e}", own.display()))),
    };
    let Some(line) = text.lines().find(|l| l.trim_start().starts_with("bind")) else {
        return Ok(None);
    };
    read(line)
        .map(Some)
        .ok_or_else(|| Error::Unreadable(line.trim().to_owned()))
}

pub(crate) fn bind(
    home: &Path,
    hyprctl: Option<&Path>,
    key: &Key,
    command: &str,
) -> Result<Applies, Error> {
    let mods: Vec<&str> = key
        .modifiers()
        .iter()
        .map(|m| match m {
            Modifier::Super => "SUPER",
            Modifier::Ctrl => "CTRL",
            Modifier::Alt => "ALT",
            Modifier::Shift => "SHIFT",
        })
        .collect();
    put(
        &own(home),
        &format!(
            "{NOTE}bind = {}, {}, exec, {command}\n",
            mods.join(" "),
            key.keysym()
        ),
    )?;
    source(&main(home), &own(home))?;
    Ok(if reload(hyprctl) {
        Applies::Now
    } else {
        Applies::AfterLogin
    })
}

pub(crate) fn clear(home: &Path, hyprctl: Option<&Path>) -> Result<(), Error> {
    if current(home)?.is_none() {
        return Ok(());
    }
    // The file stays, empty: a `source` of a file that is gone is an error
    // on the screen at every start.
    put(&own(home), NOTE)?;
    reload(hyprctl);
    Ok(())
}

/// `bind = SUPER CTRL, F, exec, …` to the key.
fn read(line: &str) -> Option<Key> {
    let (_, rest) = line.split_once('=')?;
    let mut fields = rest.split(',').map(str::trim);
    let mut mods = Vec::new();
    for m in fields
        .next()?
        .split([' ', '+', '_'])
        .filter(|m| !m.is_empty())
    {
        mods.push(match m.to_ascii_uppercase().as_str() {
            "SUPER" | "WIN" | "LOGO" | "MOD4" => Modifier::Super,
            "CTRL" | "CONTROL" => Modifier::Ctrl,
            "ALT" | "MOD1" => Modifier::Alt,
            "SHIFT" => Modifier::Shift,
            _ => return None,
        });
    }
    Key::from_keysym(&mods, fields.next()?)
}

fn put(file: &Path, text: &str) -> Result<(), Error> {
    std::fs::write(file, text).map_err(|e| Error::Tool(format!("{}: {e}", file.display())))
}

fn source(main: &Path, own: &Path) -> Result<(), Error> {
    let text = std::fs::read_to_string(main)
        .map_err(|e| Error::Tool(format!("{}: {e}", main.display())))?;
    let reached = text
        .lines()
        .map(str::trim)
        .any(|l| l.starts_with("source") && l.contains("scour.conf"));
    if reached {
        return Ok(());
    }
    let gap = if text.ends_with('\n') { "" } else { "\n" };
    crate::wm::add(
        main,
        &format!("{gap}\n# Scour's key.\nsource = {}\n", own.display()),
    )
}

fn reload(hyprctl: Option<&Path>) -> bool {
    hyprctl.is_some_and(|h| {
        Command::new(h)
            .arg("reload")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bind_line_is_read_in_the_spellings_people_write() {
        assert_eq!(
            read("bind = SUPER, F, exec, scour-open"),
            Key::parse("super+f").ok()
        );
        assert_eq!(
            read("bind=CTRL SHIFT,quotedbl,exec,x"),
            Key::parse("ctrl+shift+\"").ok()
        );
        assert_eq!(read("bind = , Print, exec, x"), Key::parse("print").ok());
        assert_eq!(read("bind = $mainMod, F, exec, x"), None);
    }
}
