//! Starting with the system, as the account itself, with no administrator.
//!
//! On Windows a value under the account's Run key runs this window with
//! `--start-service`, which starts the service out of sight and leaves — no
//! window at login, only the index kept current.
//!
//! On a Mac an agent in the account's `~/Library/LaunchAgents` runs this
//! window with `--background`: out of sight, and kept running, because the
//! window is what holds the key that opens Scour (see `resident`). It starts
//! the service as its child, as when Scour is opened, so macOS asks about
//! Desktop and Documents in Scour's name and the answers already given count.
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

/// Start Scour at login, or stop doing so. Turned on, it starts now too: a
/// window already open is left alone and the one started waits for it to be
/// quit. Turned off, the one running stays until it is quit, and nothing
/// starts it again.
#[cfg(target_os = "macos")]
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = agents().ok_or("no home folder")?;
    set_in(&dir, &exe, &log(), on)?;
    if on {
        // SAFETY: no arguments, no pointers.
        let uid = unsafe { libc::getuid() };
        // Refused when an agent of this name is loaded already: that one
        // starts again on its own once the file is back.
        let _ = std::process::Command::new("/bin/launchctl")
            .arg("bootstrap")
            .arg(format!("gui/{uid}"))
            .arg(dir.join(format!("{LABEL}.plist")))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    Ok(())
}

/// Whether an agent starts Scour at login.
#[cfg(target_os = "macos")]
pub fn is_on() -> bool {
    agents().is_some_and(|dir| dir.join(format!("{LABEL}.plist")).is_file())
}

/// An agent written for a copy of Scour that has since moved — out of
/// Downloads, into Applications — or by an older Scour is written again for
/// this one. It counts from the next login.
#[cfg(target_os = "macos")]
pub fn keep_current() {
    let (Some(dir), Ok(exe)) = (agents(), std::env::current_exe()) else {
        return;
    };
    let file = dir.join(format!("{LABEL}.plist"));
    let wanted = plist(&exe, &file, &log());
    if let Ok(held) = std::fs::read_to_string(&file)
        && held != wanted
    {
        let _ = std::fs::write(&file, wanted);
    }
}

#[cfg(target_os = "macos")]
fn agents() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library/LaunchAgents"))
}

/// Where the window started at login says what it says: which key it holds.
#[cfg(target_os = "macos")]
fn log() -> std::path::PathBuf {
    scour_config::Config::load_or_default()
        .0
        .state_dir()
        .join("scour-gui.log")
}

/// [`set`], into `dir`.
#[cfg(any(test, target_os = "macos"))]
fn set_in(
    dir: &std::path::Path,
    exe: &std::path::Path,
    log: &std::path::Path,
    on: bool,
) -> Result<(), String> {
    let file = dir.join(format!("{LABEL}.plist"));
    if on {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(&file, plist(exe, &file, log)).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// The agent: this window, out of sight, in the session a person sits at —
/// where a key can be held — and not in one an `ssh` opens. **Kept running
/// for as long as the agent's own file is there**: quit or crashed, it is
/// started again; the file taken away, it is not, and the one running is
/// left alone. Interactive: launchd does not slow it down as a background
/// job, so the key opens it at once. The service it starts leaves its
/// process group; launchd is told not to take the service with it.
/// Login Items names it after Scour only for a program signed with a Team
/// ID: signed ad hoc, the key is ignored and the list says `scour-gui`.
#[cfg(any(test, target_os = "macos"))]
fn plist(exe: &std::path::Path, file: &std::path::Path, log: &std::path::Path) -> String {
    let escape = |p: &std::path::Path| {
        p.display()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (exe, file, log) = (escape(exe), escape(file), escape(log));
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
		<string>--background</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>PathState</key>
		<dict>
			<key>{file}</key>
			<true/>
		</dict>
	</dict>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>AbandonProcessGroup</key>
	<true/>
	<key>StandardErrorPath</key>
	<string>{log}</string>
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
    use std::path::Path;

    #[test]
    fn the_agent_keeps_this_window_running_out_of_sight_while_its_file_is_there() {
        let text = plist(
            Path::new("/Apps/R&D <old>/Scour.app/Contents/MacOS/scour-gui"),
            Path::new("/Users/a/Library/LaunchAgents/x.plist"),
            Path::new("/Users/a/state/scour-gui.log"),
        );
        assert!(text.contains(
            "<string>/Apps/R&amp;D &lt;old&gt;/Scour.app/Contents/MacOS/scour-gui</string>"
        ));
        assert!(text.contains("<string>--background</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(text.contains(
            "<key>PathState</key>\n\t\t<dict>\n\t\t\t<key>/Users/a/Library/LaunchAgents/x.plist</key>\n\t\t\t<true/>"
        ));
        assert!(text.contains("<string>Interactive</string>"));
        assert!(text.contains("<string>Aqua</string>"));
    }

    #[test]
    fn turning_it_on_writes_the_agent_and_off_takes_it_away() {
        let home = std::env::temp_dir().join(format!("scour-agent-{}", std::process::id()));
        let agents = home.join("Library/LaunchAgents");
        let file = agents.join(format!("{LABEL}.plist"));
        let exe = Path::new("/Applications/Scour.app/Contents/MacOS/scour-gui");
        let log = Path::new("/tmp/scour-gui.log");
        set_in(&agents, exe, log, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            plist(exe, &file, log)
        );
        set_in(&agents, exe, log, false).unwrap();
        assert!(!file.exists());
        // Off twice is still off.
        set_in(&agents, exe, log, false).unwrap();
        std::fs::remove_dir(&agents).unwrap();
        std::fs::remove_dir(home.join("Library")).unwrap();
        std::fs::remove_dir(&home).unwrap();
    }
}
