//! Which desktop this is, which programs speak to it, and what the key runs.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The Flatpak application id, which is what a key runs inside the sandbox.
pub const FLATPAK_APP: &str = "com.revisetouch.Scour";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Gnome,
    Kde,
    Cosmic,
    Cinnamon,
    Mate,
    Xfce,
    Sway,
    I3,
    /// Bound when it is configured by `hyprland.conf`, named when by Lua.
    Hyprland,
    /// The key is the Start menu shortcut's.
    Windows,
    /// The key is held by Scour's own service.
    Mac,
    /// A sandbox: its `gsettings` reach nobody's desktop.
    Flatpak,
    Other,
}

impl Desktop {
    /// A name, not a word: no catalogue translates GNOME.
    pub fn name(self) -> &'static str {
        match self {
            Desktop::Gnome => "GNOME",
            Desktop::Kde => "KDE",
            Desktop::Cosmic => "COSMIC",
            Desktop::Cinnamon => "Cinnamon",
            Desktop::Mate => "MATE",
            Desktop::Xfce => "XFCE",
            Desktop::Sway => "Sway",
            Desktop::I3 => "i3",
            Desktop::Hyprland => "Hyprland",
            Desktop::Windows => "Windows",
            Desktop::Mac => "macOS",
            Desktop::Flatpak => "Flatpak",
            Desktop::Other => "other",
        }
    }
}

/// Which system this is. A field rather than a `cfg`, so a test on one can
/// ask about another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Os {
    /// Linux and the BSDs: the desktop decides.
    #[default]
    Unix,
    Windows,
    Mac,
}

impl Os {
    /// Two combinations this system can take, in the neutral spelling: what a
    /// field shows before anything is typed. The first is the one Scour
    /// offers, and on Windows and a Mac the one it comes with.
    pub fn examples(self) -> [&'static str; 2] {
        match self {
            Os::Windows => [crate::hotkey::WINDOWS_DEFAULT, "ctrl+shift+s"],
            Os::Mac => [crate::kept::MAC_DEFAULT, "ctrl+alt+s"],
            Os::Unix => ["super+f", "ctrl+alt+s"],
        }
    }

    pub fn this() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Unix
        }
    }
}

/// What was found on this machine. Built by [`Tools::detect`], or by hand in a
/// test that points the fields at stubs.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub gsettings: Option<PathBuf>,
    /// Does `gsettings` answer for GNOME's media-keys schema? Asked once here,
    /// so nothing else has to start a process to find out.
    pub gnome_keys: bool,
    pub kwriteconfig: Option<PathBuf>,
    pub kreadconfig: Option<PathBuf>,
    pub xfconf: Option<PathBuf>,
    pub swaymsg: Option<PathBuf>,
    pub i3msg: Option<PathBuf>,
    pub hyprctl: Option<PathBuf>,
    /// `XDG_CONFIG_HOME`, or `~/.config`: where COSMIC, Sway, i3 and Hyprland
    /// keep what they read.
    pub config_home: Option<PathBuf>,
    /// `XDG_CURRENT_DESKTOP`, as given.
    pub desktop_var: String,
    /// `/.flatpak-info` exists.
    pub sandboxed: bool,
    /// The face's own executable; `scour-gui` beside it is what the key runs.
    pub exe: Option<PathBuf>,
    /// Scour's GNOME Shell extension is where the shell looks for one: what
    /// lets the key bring an open window forward.
    pub shell_extension: bool,
    pub os: Os,
    /// The file a Mac's key is kept in. See [`crate::kept`].
    pub kept: Option<PathBuf>,
}

impl Tools {
    pub fn detect() -> Tools {
        let sandboxed = Path::new("/.flatpak-info").exists();
        let gsettings = which("gsettings");
        let gnome_keys = !sandboxed
            && gsettings.as_deref().is_some_and(|g| {
                Command::new(g)
                    .args(["get", crate::gnome::SCHEMA, "custom-keybindings"])
                    .output()
                    .is_ok_and(|o| o.status.success())
            });
        Tools {
            gsettings,
            gnome_keys,
            kwriteconfig: which("kwriteconfig6").or_else(|| which("kwriteconfig5")),
            kreadconfig: which("kreadconfig6").or_else(|| which("kreadconfig5")),
            xfconf: which("xfconf-query"),
            swaymsg: which("swaymsg"),
            i3msg: which("i3-msg"),
            hyprctl: which("hyprctl"),
            config_home: std::env::var_os("XDG_CONFIG_HOME")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))),
            desktop_var: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            sandboxed,
            exe: std::env::current_exe().ok(),
            shell_extension: !sandboxed && shell_extension_installed(),
            os: Os::this(),
            kept: std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join("Library/Application Support/Scour/hotkey")),
        }
    }

    /// The sandbox first; then the desktop the session names, when what
    /// speaks to it is there; GNOME when its schema answers and the session
    /// names GNOME, a desktop built on it, or nothing. The schema alone is not
    /// enough: it is installed beside COSMIC and many others, where nothing
    /// listens to a key written into it.
    pub fn desktop(&self) -> Desktop {
        match self.os {
            Os::Windows => return Desktop::Windows,
            Os::Mac => return Desktop::Mac,
            Os::Unix => {}
        }
        if self.sandboxed {
            return Desktop::Flatpak;
        }
        let session = self.desktop_var.to_ascii_uppercase();
        let says = |name: &str| session.split([':', ';']).any(|part| part.trim() == name);
        if session.contains("KDE") && self.kwriteconfig.is_some() && self.kreadconfig.is_some() {
            return Desktop::Kde;
        }
        let files = self.config_home.is_some();
        let named = [
            ("COSMIC", Desktop::Cosmic, files),
            ("HYPRLAND", Desktop::Hyprland, files),
            ("SWAY", Desktop::Sway, files),
            ("I3", Desktop::I3, files),
            ("XFCE", Desktop::Xfce, self.xfconf.is_some()),
            ("X-CINNAMON", Desktop::Cinnamon, self.gsettings.is_some()),
            ("CINNAMON", Desktop::Cinnamon, self.gsettings.is_some()),
            ("MATE", Desktop::Mate, self.gsettings.is_some()),
        ];
        for (name, desktop, reachable) in named {
            if says(name) {
                return if reachable { desktop } else { Desktop::Other };
            }
        }
        let on_gnome = session.is_empty()
            || ["GNOME", "BUDGIE", "UNITY"]
                .iter()
                .any(|d| session.contains(d));
        if on_gnome && self.gnome_keys && self.gsettings.is_some() {
            return Desktop::Gnome;
        }
        Desktop::Other
    }

    /// What the key runs: the launcher beside this executable, which opens the
    /// face somebody last switched to — so a tarball unpacked into a home
    /// directory binds itself and not an older install; the bare name when
    /// nothing is beside it; the Flatpak command in a sandbox. On Windows the
    /// launcher is a shell script and the window is what there is.
    pub fn command(&self) -> String {
        if self.sandboxed {
            return format!("flatpak run {FLATPAK_APP}");
        }
        let name = match self.os {
            Os::Windows => "scour-gui.exe",
            _ => "scour-open",
        };
        self.exe
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| dir.join(name))
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| name.to_owned())
    }
}

/// The user's data directory, then the system's, as the shell searches them.
fn shell_extension_installed() -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    home.into_iter()
        .chain(std::env::split_paths(&system))
        .any(|dir| {
            dir.join("gnome-shell/extensions")
                .join(crate::gnome::EXTENSION)
                .join("metadata.json")
                .is_file()
        })
}

/// The first executable of that name on `PATH`.
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}
