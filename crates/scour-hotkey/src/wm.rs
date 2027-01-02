//! Sway and i3: a `bindsym` line in a file of Scour's own, which the window
//! manager's configuration includes.
//!
//! Neither has a store a program may write a key into; both read `include`.
//! So the key lives in `config.d/scour.conf` beside the configuration, and
//! the configuration is given one `include` line if nothing in it already
//! reaches that file. Sway takes the binding at once through `swaymsg`; i3
//! has no such command and is told to read its configuration again.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::hotkey::{Applies, Error};
use crate::key::{Key, Modifier};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wm {
    Sway,
    I3,
}

impl Wm {
    fn dir(self) -> &'static str {
        match self {
            Wm::Sway => "sway",
            Wm::I3 => "i3",
        }
    }

    fn own(self, home: &Path) -> PathBuf {
        home.join(self.dir()).join("config.d/scour.conf")
    }

    fn main(self, home: &Path) -> PathBuf {
        home.join(self.dir()).join("config")
    }
}

const NOTE: &str = "# Scour's key. Written by Scour; its settings change it.\n";

pub(crate) fn current(wm: Wm, home: &Path) -> Result<Option<Key>, Error> {
    let own = wm.own(home);
    let text = match std::fs::read_to_string(&own) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::Tool(format!("{}: {e}", own.display()))),
    };
    let Some(combo) = text.lines().find_map(combo) else {
        return Ok(None);
    };
    read(combo)
        .map(Some)
        .ok_or_else(|| Error::Unreadable(combo.to_owned()))
}

pub(crate) fn bind(
    wm: Wm,
    home: &Path,
    msg: Option<&Path>,
    key: &Key,
    command: &str,
) -> Result<Applies, Error> {
    let before = current(wm, home).ok().flatten();
    let combo = spell(key);
    put(
        &wm.own(home),
        &format!("{NOTE}bindsym {combo} exec {command}\n"),
    )?;
    include(&wm.main(home), &wm.own(home))?;
    let told = match wm {
        Wm::Sway => {
            if let Some(old) = before.filter(|old| old != key) {
                tell(msg, &["unbindsym", &spell(&old)]);
            }
            tell(msg, &["bindsym", &combo, "exec", command])
        }
        Wm::I3 => tell(msg, &["reload"]),
    };
    Ok(if told {
        Applies::Now
    } else {
        Applies::AfterLogin
    })
}

pub(crate) fn clear(wm: Wm, home: &Path, msg: Option<&Path>) -> Result<(), Error> {
    let Some(old) = current(wm, home)? else {
        return Ok(());
    };
    // The file stays, empty: an `include` of a file that is gone is an error
    // in i3's log at every start.
    put(&wm.own(home), NOTE)?;
    match wm {
        Wm::Sway => tell(msg, &["unbindsym", &spell(&old)]),
        Wm::I3 => tell(msg, &["reload"]),
    };
    Ok(())
}

/// `Mod4+Ctrl+Mod1+Shift+f`.
fn spell(key: &Key) -> String {
    let mut parts: Vec<String> = key
        .modifiers()
        .iter()
        .map(|m| {
            match m {
                Modifier::Super => "Mod4",
                Modifier::Ctrl => "Ctrl",
                Modifier::Alt => "Mod1",
                Modifier::Shift => "Shift",
            }
            .to_owned()
        })
        .collect();
    parts.push(key.keysym());
    parts.join("+")
}

fn read(combo: &str) -> Option<Key> {
    let mut mods = Vec::new();
    let mut parts: Vec<&str> = combo.split('+').collect();
    // `Ctrl+plus` ends in a name; a combination never ends in a bare `+`.
    let sym = parts.pop()?;
    for m in parts {
        mods.push(match m.to_ascii_lowercase().as_str() {
            "mod4" | "super" => Modifier::Super,
            "ctrl" | "control" => Modifier::Ctrl,
            "mod1" | "alt" => Modifier::Alt,
            "shift" => Modifier::Shift,
            _ => return None,
        });
    }
    Key::from_keysym(&mods, sym)
}

/// The combination of a `bindsym` line, past any `--flag`.
fn combo(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    if words.next()? != "bindsym" {
        return None;
    }
    words.find(|w| !w.starts_with("--"))
}

fn put(file: &Path, text: &str) -> Result<(), Error> {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(file, text).map_err(|e| Error::Tool(format!("{}: {e}", file.display())))
}

/// Make sure the configuration reaches `own`: by a line that already takes
/// in `config.d`, or by one added at the end.
fn include(main: &Path, own: &Path) -> Result<(), Error> {
    let text = std::fs::read_to_string(main).map_err(|e| {
        Error::Tool(format!(
            "{}: {e} — the key is included from this file, so it has to be there",
            main.display()
        ))
    })?;
    let reached = text.lines().map(str::trim).any(|l| {
        l.strip_prefix("include")
            .is_some_and(|rest| rest.contains("config.d/*") || rest.contains("scour.conf"))
    });
    if reached {
        return Ok(());
    }
    let gap = if text.ends_with('\n') { "" } else { "\n" };
    add(
        main,
        &format!("{gap}\n# Scour's key.\ninclude {}\n", own.display()),
    )
}

/// Lines at the end of a configuration somebody wrote. What is there is not
/// written again: a full disk would leave half of it.
pub(crate) fn add(file: &Path, lines: &str) -> Result<(), Error> {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .append(true)
        .open(file)
        .and_then(|mut f| f.write_all(lines.as_bytes()))
        .map_err(|e| Error::Tool(format!("{}: {e}", file.display())))
}

/// Say it to the running window manager. `false` when there is nobody to
/// tell or it refused: the file is written all the same.
fn tell(msg: Option<&Path>, words: &[&str]) -> bool {
    msg.is_some_and(|msg| {
        Command::new(msg)
            .arg("--")
            .args(words)
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spelling_round_trips() {
        for (ours, theirs) in [
            ("super+f", "Mod4+f"),
            ("ctrl+\"", "Ctrl+quotedbl"),
            ("super+ctrl+alt+shift+F2", "Mod4+Ctrl+Mod1+Shift+F2"),
            ("ctrl++", "Ctrl+plus"),
            ("alt+return", "Mod1+Return"),
        ] {
            let key = Key::parse(ours).expect(ours);
            assert_eq!(spell(&key), theirs);
            assert_eq!(read(theirs), Some(key), "{theirs}");
        }
        assert_eq!(read("Mod5+f"), None);
    }

    #[test]
    fn a_flag_before_the_combination_is_passed_over() {
        assert_eq!(combo("bindsym --to-code Mod4+f exec x"), Some("Mod4+f"));
        assert_eq!(combo("# bindsym Mod4+f exec x"), None);
    }
}
