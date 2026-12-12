//! The desktop's key that opens Scour: what it is, setting it, clearing it.
//!
//! GNOME keeps custom keybindings in dconf and is spoken to through `gsettings`,
//! and Cinnamon and MATE the same way under schemas of their own; KDE keeps
//! them in `kglobalshortcutsrc`, through `kwriteconfig`; XFCE in a channel,
//! through `xfconf-query`; COSMIC in a file its compositor watches. Sway, i3
//! and Hyprland have a configuration and no store, so the key is a line in a
//! file of Scour's own that the configuration includes. A Mac has
//! nowhere to write one, and Windows started Scour three seconds late through
//! the Start menu shortcut's, so on both Scour holds it ([`listen`]) and a
//! file says which. Anywhere else, and inside a Flatpak, a program cannot
//! bind: it can only say which command to bind, and the face says it.

mod cinnamon;
mod cosmic;
mod desktop;
mod gnome;
mod hotkey;
mod hypr;
mod kde;
mod kept;
mod key;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;
mod wm;
mod xfce;

pub use desktop::{Desktop, FLATPAK_APP, Os, Tools};
pub use hotkey::{Applies, Error, Hotkey, Status, WINDOWS_DEFAULT, WINDOWS_REFUSED};
pub use kept::{MAC_DEFAULT, MAC_REFUSED};
pub use key::{Key, KeyError, Modifier, WinKey};
#[cfg(target_os = "macos")]
pub use mac::listen;
#[cfg(windows)]
pub use windows::{listen, listening, stop_listening};
