//! The desktop's stand-ins, for `scour-phone`: never the live service's own
//! folders, so a look at the phone's face changes nothing of the desktop's.

use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// `SCOUR_PHONE_HOME`, or a folder of its own under the temporary one.
pub(crate) fn home() -> PathBuf {
    std::env::var_os("SCOUR_PHONE_HOME").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("scour-phone"))
}

pub(crate) fn language() -> String {
    scour_i18n::system_language()
}

pub(crate) fn open(url: &str) -> io::Result<()> {
    Command::new("xdg-open").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}

/// The desktop has no search of its own to hand words to: the fallback
/// engine's page.
pub(crate) fn web_search(_words: &str, fallback: &str) -> io::Result<()> {
    open(fallback)
}

pub(crate) fn copy(text: &str) -> io::Result<()> {
    eprintln!("scour-phone: copied {text:?}");
    Ok(())
}

pub(crate) fn fetch(url: &str) -> io::Result<Vec<u8>> {
    let out = Command::new("curl").args(["-sfL", "--max-time", "3", "--", url]).stderr(Stdio::null()).output()?;
    if out.status.success() { Ok(out.stdout) } else { Err(io::Error::other("curl failed")) }
}
