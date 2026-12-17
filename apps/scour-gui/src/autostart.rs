//! Starting with the system, as the account itself, with no administrator:
//! on Windows a value under the account's Run key, on a Mac an agent in the
//! account's `~/Library/LaunchAgents`. Either runs this window with
//! `--start-service`, which starts the service out of sight and leaves — no
//! window at login, only the index kept current. On a Mac it is also what
//! holds the key that opens Scour: without it the key does nothing until
//! Scour has been opened once since the Mac started.
//!
//! The agent runs the window rather than the service so the service is the
//! window's child, as when Scour is opened: macOS asks about Desktop and
//! Documents in Scour's name, and the answers already given count.
//!
//! On Linux there is nothing to do here: `install.sh` and the packages set up
//! a systemd unit.

#[cfg(windows)]
pub(crate) const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const VALUE: &str = "Scour";

/// Whether this platform starts things this way at all.
pub const OFFERED: bool = cfg!(any(windows, target_os = "macos"));

/// The agent's name, and its file's.
#[cfg(any(test, target_os = "macos"))]
const LABEL: &str = "com.revisetouch.Scour.start";

/// `reg.exe`, without the console window a GUI program's child would open.
#[cfg(windows)]
pub(crate) fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

/// Start the service with Windows, or stop doing so.
#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    set_for(&exe, on)
}

/// [`set`], for a window other than this one: the copy a move to the session
/// has just put in place.
#[cfg(windows)]
pub fn set_for(exe: &std::path::Path, on: bool) -> Result<(), String> {
    let out = if on {
        let command = format!("\"{}\" --start-service", exe.display());
        reg(&[
            "add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &command, "/f",
        ])
    } else {
        reg(&["delete", RUN_KEY, "/v", VALUE, "/f"])
    }
    .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Whether the account's Run key starts Scour.
#[cfg(windows)]
pub fn is_on() -> bool {
    reg(&["query", RUN_KEY, "/v", VALUE]).is_ok_and(|o| o.status.success())
}

/// Start the service at login, or stop doing so. Takes effect at the next
/// login: now, the window that asks has started the service already.
#[cfg(target_os = "macos")]
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = agents().ok_or("no home folder")?;
    set_in(&dir, &exe, on)
}

/// Whether an agent starts Scour at login.
#[cfg(target_os = "macos")]
pub fn is_on() -> bool {
    agents().is_some_and(|dir| dir.join(format!("{LABEL}.plist")).is_file())
}

/// An agent written for a copy of Scour that has since moved — out of
/// Downloads, into Applications — starts nothing: written again for this one.
#[cfg(target_os = "macos")]
pub fn keep_current() {
    let (Some(dir), Ok(exe)) = (agents(), std::env::current_exe()) else {
        return;
    };
    let file = dir.join(format!("{LABEL}.plist"));
    if let Ok(held) = std::fs::read_to_string(&file)
        && held != plist(&exe)
    {
        let _ = std::fs::write(&file, plist(&exe));
    }
}

#[cfg(target_os = "macos")]
fn agents() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library/LaunchAgents"))
}

/// [`set`], into `dir`.
#[cfg(any(test, target_os = "macos"))]
fn set_in(dir: &std::path::Path, exe: &std::path::Path, on: bool) -> Result<(), String> {
    let file = dir.join(format!("{LABEL}.plist"));
    if on {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(&file, plist(exe)).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// The agent: this window with `--start-service`, once at login, in the
/// session a person sits at — where a key can be held — and not in one an
/// `ssh` opens. The service leaves the window's process group, and the
/// window leaves at once; launchd is told not to take the service with it.
/// Login Items names it after Scour only for a program signed with a Team
/// ID: signed ad hoc, the key is ignored and the list says `scour-gui`.
#[cfg(any(test, target_os = "macos"))]
fn plist(exe: &std::path::Path) -> String {
    let exe = exe
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>--start-service</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>AbandonProcessGroup</key>
	<true/>
	<key>AssociatedBundleIdentifiers</key>
	<array>
		<string>com.revisetouch.Scour</string>
	</array>
</dict>
</plist>
"#
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_on() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set(_on: bool) -> Result<(), String> {
    Err("starting with the system is set up by the installer here".into())
}

#[cfg(test)]
mod tests {
    use super::{LABEL, plist, set_in};

    #[test]
    fn the_agent_starts_this_window_out_of_sight_once_at_login() {
        let text = plist(std::path::Path::new(
            "/Apps/R&D <old>/Scour.app/Contents/MacOS/scour-gui",
        ));
        assert!(text.contains(
            "<string>/Apps/R&amp;D &lt;old&gt;/Scour.app/Contents/MacOS/scour-gui</string>"
        ));
        assert!(text.contains("<string>--start-service</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(text.contains("<string>Aqua</string>"));
        assert!(
            !text.contains("KeepAlive"),
            "the window leaves at once; nothing to keep alive"
        );
    }

    #[test]
    fn turning_it_on_writes_the_agent_and_off_takes_it_away() {
        let home = std::env::temp_dir().join(format!("scour-agent-{}", std::process::id()));
        let agents = home.join("Library/LaunchAgents");
        let file = agents.join(format!("{LABEL}.plist"));
        let exe = std::path::Path::new("/Applications/Scour.app/Contents/MacOS/scour-gui");
        set_in(&agents, exe, true).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), plist(exe));
        set_in(&agents, exe, false).unwrap();
        assert!(!file.exists());
        // Off twice is still off.
        set_in(&agents, exe, false).unwrap();
        std::fs::remove_dir(&agents).unwrap();
        std::fs::remove_dir(home.join("Library")).unwrap();
        std::fs::remove_dir(&home).unwrap();
    }
}
