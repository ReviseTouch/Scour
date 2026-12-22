//! The one door: ask, bind, clear, on whatever desktop this is.

use std::fmt;

use crate::desktop::{Desktop, Tools};
use crate::key::Key;
use crate::wm::Wm;
use crate::{cinnamon, cosmic, gnome, hypr, kde, wm, xfce};

/// What the desktop says about Scour's key right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Bound(Key),
    Unbound,
    /// This program cannot bind here. `command` is what a person binds by hand.
    CannotBind {
        command: String,
    },
}

/// When a binding just written starts working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    Now,
    /// KDE reads the file at login, or when `kglobalaccel` is restarted; a
    /// window manager that could not be told reads its own when it starts.
    AfterLogin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A desktop this crate cannot speak to.
    Unsupported,
    /// Inside a Flatpak: `gsettings` there reaches nobody's desktop.
    Sandboxed,
    /// The tool ran and refused; its own words.
    Tool(String),
    /// A binding in a spelling this crate does not read.
    Unreadable(String),
    /// A combination this system cannot take, and why — a msgid, which is the
    /// sentence a face shows: Windows has no shortcut on the Windows key.
    Refused(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported => write!(f, "this desktop cannot be bound from here"),
            Error::Sandboxed => write!(f, "a sandboxed program cannot bind a key"),
            Error::Tool(why) => write!(f, "{why}"),
            Error::Unreadable(s) => write!(f, "a binding in a spelling not read here: {s}"),
            Error::Refused(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Hotkey {
    tools: Tools,
}

impl Hotkey {
    pub fn detect() -> Hotkey {
        Hotkey::new(Tools::detect())
    }

    pub fn new(tools: Tools) -> Hotkey {
        Hotkey { tools }
    }

    pub fn tools(&self) -> &Tools {
        &self.tools
    }

    pub fn desktop(&self) -> Desktop {
        self.tools.desktop()
    }

    /// Can this program write a binding here at all?
    pub fn can_bind(&self) -> bool {
        match self.desktop() {
            Desktop::Hyprland => self
                .tools
                .config_home
                .as_deref()
                .is_some_and(hypr::writable),
            Desktop::Flatpak | Desktop::Other => false,
            _ => true,
        }
    }

    /// What the key runs, or would run.
    pub fn command(&self) -> String {
        self.tools.command()
    }

    pub fn status(&self) -> Result<Status, Error> {
        if !self.can_bind() {
            return Ok(Status::CannotBind {
                command: self.command(),
            });
        }
        let bound = match self.desktop() {
            Desktop::Gnome => gnome::current(self.gsettings()?)?,
            Desktop::Kde => kde::current(self.kreadconfig()?)?,
            Desktop::Cosmic => cosmic::current(&self.cosmic()?, &self.command())?,
            Desktop::Cinnamon => cinnamon::current(self.gsettings()?)?,
            Desktop::Mate => cinnamon::mate::current(self.gsettings()?)?,
            Desktop::Xfce => xfce::current(self.xfconf()?, &self.command())?,
            Desktop::Sway => wm::current(Wm::Sway, self.config_home()?)?,
            Desktop::I3 => wm::current(Wm::I3, self.config_home()?)?,
            Desktop::Hyprland => hypr::current(self.config_home()?)?,
            Desktop::Windows => windows_current()?,
            Desktop::Mac => crate::kept::current(self.kept()?)?,
            Desktop::Flatpak | Desktop::Other => {
                return Ok(Status::CannotBind {
                    command: self.command(),
                });
            }
        };
        Ok(bound.map_or(Status::Unbound, Status::Bound))
    }

    /// The desktop's other keys that already open Scour, each with the name
    /// the desktop gives it, or by their command where it gives none. GNOME
    /// and COSMIC are read; elsewhere none are known.
    pub fn others(&self) -> Vec<(String, Key)> {
        match self.desktop() {
            Desktop::Gnome => self
                .gsettings()
                .ok()
                .and_then(|g| gnome::others(g).ok())
                .unwrap_or_default(),
            Desktop::Cosmic => self
                .cosmic()
                .ok()
                .and_then(|file| cosmic::others(&file, &self.command()).ok())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Write `key` as the one that runs [`Hotkey::command`].
    pub fn bind(&self, key: &Key) -> Result<Applies, Error> {
        match self.desktop() {
            Desktop::Gnome => {
                gnome::bind(self.gsettings()?, key, &self.command())?;
                // Without it the key still opens Scour, just not forward.
                if self.tools.shell_extension {
                    let _ = gnome::enable_extension(self.gsettings()?);
                }
                Ok(Applies::Now)
            }
            Desktop::Kde => {
                kde::bind(self.kwriteconfig()?, key)?;
                Ok(Applies::AfterLogin)
            }
            Desktop::Cosmic => {
                cosmic::bind(&self.cosmic()?, key, &self.command())?;
                Ok(Applies::Now)
            }
            Desktop::Cinnamon => {
                cinnamon::bind(self.gsettings()?, key, &self.command())?;
                Ok(Applies::Now)
            }
            Desktop::Mate => {
                cinnamon::mate::bind(self.gsettings()?, key, &self.command())?;
                Ok(Applies::Now)
            }
            Desktop::Xfce => {
                xfce::bind(self.xfconf()?, key, &self.command())?;
                Ok(Applies::Now)
            }
            Desktop::Sway => wm::bind(
                Wm::Sway,
                self.config_home()?,
                self.tools.swaymsg.as_deref(),
                key,
                &self.command(),
            ),
            Desktop::I3 => wm::bind(
                Wm::I3,
                self.config_home()?,
                self.tools.i3msg.as_deref(),
                key,
                &self.command(),
            ),
            Desktop::Hyprland if self.can_bind() => hypr::bind(
                self.config_home()?,
                self.tools.hyprctl.as_deref(),
                key,
                &self.command(),
            ),
            Desktop::Hyprland => Err(Error::Unsupported),
            Desktop::Windows => {
                windows_bind(key, std::path::Path::new(&self.command()))?;
                Ok(Applies::Now)
            }
            Desktop::Mac => {
                crate::kept::bind(self.kept()?, key)?;
                Ok(Applies::Now)
            }
            Desktop::Flatpak => Err(Error::Sandboxed),
            Desktop::Other => Err(Error::Unsupported),
        }
    }

    pub fn clear(&self) -> Result<(), Error> {
        match self.desktop() {
            Desktop::Gnome => gnome::clear(self.gsettings()?),
            Desktop::Kde => kde::clear(self.kwriteconfig()?),
            Desktop::Cosmic => cosmic::clear(&self.cosmic()?, &self.command()),
            Desktop::Cinnamon => cinnamon::clear(self.gsettings()?),
            Desktop::Mate => cinnamon::mate::clear(self.gsettings()?),
            Desktop::Xfce => xfce::clear(self.xfconf()?, &self.command()),
            Desktop::Sway => {
                wm::clear(Wm::Sway, self.config_home()?, self.tools.swaymsg.as_deref())
            }
            Desktop::I3 => wm::clear(Wm::I3, self.config_home()?, self.tools.i3msg.as_deref()),
            Desktop::Hyprland if self.can_bind() => {
                hypr::clear(self.config_home()?, self.tools.hyprctl.as_deref())
            }
            Desktop::Hyprland => Err(Error::Unsupported),
            Desktop::Windows => windows_clear(),
            Desktop::Mac => crate::kept::clear(self.kept()?),
            Desktop::Flatpak => Err(Error::Sandboxed),
            Desktop::Other => Err(Error::Unsupported),
        }
    }

    fn kept(&self) -> Result<&std::path::Path, Error> {
        self.tools.kept.as_deref().ok_or(Error::Unsupported)
    }

    fn config_home(&self) -> Result<&std::path::Path, Error> {
        self.tools.config_home.as_deref().ok_or(Error::Unsupported)
    }

    fn cosmic(&self) -> Result<std::path::PathBuf, Error> {
        Ok(self.config_home()?.join(cosmic::FILE))
    }

    fn xfconf(&self) -> Result<&std::path::Path, Error> {
        self.tools.xfconf.as_deref().ok_or(Error::Unsupported)
    }

    fn gsettings(&self) -> Result<&std::path::Path, Error> {
        self.tools.gsettings.as_deref().ok_or(Error::Unsupported)
    }

    fn kwriteconfig(&self) -> Result<&std::path::Path, Error> {
        self.tools.kwriteconfig.as_deref().ok_or(Error::Unsupported)
    }

    fn kreadconfig(&self) -> Result<&std::path::Path, Error> {
        self.tools.kreadconfig.as_deref().ok_or(Error::Unsupported)
    }
}

#[cfg(windows)]
use crate::windows::{bind as windows_bind, clear as windows_clear, current as windows_current};

/// Asked about Windows from somewhere else: nothing here can answer.
#[cfg(not(windows))]
fn windows_current() -> Result<Option<Key>, Error> {
    Err(Error::Unsupported)
}

#[cfg(not(windows))]
fn windows_bind(key: &Key, _target: &std::path::Path) -> Result<(), Error> {
    // What Scour cannot hold is the same question on any system.
    if key.windows_held() {
        Err(Error::Unsupported)
    } else {
        Err(Error::Refused(WINDOWS_REFUSED))
    }
}

#[cfg(not(windows))]
fn windows_clear() -> Result<(), Error> {
    Err(Error::Unsupported)
}

/// The key the Start menu shortcut is given when Scour is installed.
pub const WINDOWS_DEFAULT: &str = "ctrl+alt+f";

/// Why a combination cannot open Scour on Windows. A msgid.
pub const WINDOWS_REFUSED: &str = "On Windows the key is Ctrl, Alt or Shift, or the Windows key alone, with a letter, a digit, a punctuation key, a function key or a named key.";
