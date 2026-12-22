//! XFCE: a property of the `xfce4-keyboard-shortcuts` channel, named by the
//! combination and holding the command, through `xfconf-query`.

use std::path::Path;
use std::process::Command;

use crate::hotkey::Error;
use crate::key::Key;

const CHANNEL: &str = "xfce4-keyboard-shortcuts";
const CUSTOM: &str = "/commands/custom/";

pub(crate) fn current(xfconf: &Path, command: &str) -> Result<Option<Key>, Error> {
    Ok(ours(xfconf, command)?
        .iter()
        .find_map(|prop| Key::from_gnome(prop.strip_prefix(CUSTOM)?)))
}

pub(crate) fn bind(xfconf: &Path, key: &Key, command: &str) -> Result<(), Error> {
    clear(xfconf, command)?;
    // GTK's spelling of an accelerator, which says Primary for Ctrl.
    let prop = format!("{CUSTOM}{}", key.gnome().replace("<Control>", "<Primary>"));
    run(xfconf, &["-p", &prop, "-n", "-t", "string", "-s", command])?;
    Ok(())
}

pub(crate) fn clear(xfconf: &Path, command: &str) -> Result<(), Error> {
    for prop in ours(xfconf, command)? {
        run(xfconf, &["-p", &prop, "-r"])?;
    }
    Ok(())
}

/// The properties whose command is Scour's launcher.
fn ours(xfconf: &Path, command: &str) -> Result<Vec<String>, Error> {
    let listed = run(xfconf, &["-l", "-v"])?;
    Ok(listed
        .lines()
        .filter_map(|line| {
            let (prop, value) = line.trim().split_once(char::is_whitespace)?;
            let value = value.trim();
            let program = value.split_whitespace().next().unwrap_or("");
            (prop.starts_with(CUSTOM)
                && (value == command || program.rsplit('/').next() == Some("scour-open")))
            .then(|| prop.to_owned())
        })
        .collect())
}

fn run(xfconf: &Path, args: &[&str]) -> Result<String, Error> {
    let out = Command::new(xfconf)
        .args(["-c", CHANNEL])
        .args(args)
        .output()
        .map_err(|e| Error::Tool(format!("{}: {e}", xfconf.display())))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(Error::Tool(format!(
            "xfconf-query {}: {err}",
            args.join(" ")
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
