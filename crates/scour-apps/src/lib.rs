//! What can be started on this machine, and starting it: the applications the
//! system lists (desktop entries, the Start menu, `/Applications`) and a
//! program file found in the index (an AppImage, a portable `.exe`, an `.app`
//! on any disk), each read as one [`App`].
//!
//! Everything here runs in the person's own session. The Windows service is
//! LocalSystem: a program it started would run as the machine, out of sight.

mod runs;
pub use runs::{Run, Runs, stamp};

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod linux;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
use linux as os;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod names;
#[cfg(target_os = "android")]
use android as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as os;

use std::path::{Path, PathBuf};

/// One thing that can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Stable across readings: a desktop entry's file name, an app's AUMID,
    /// a bundle's or a program file's path. What [`Runs`] counts by.
    pub id: String,
    /// What to call it, in the reader's language where the system has one.
    pub name: String,
    /// What it is, where the system says: "Web Browser".
    pub generic: String,
    /// Other names it answers to: its English name, keywords, its file's name.
    pub also: Vec<String>,
    /// An icon theme's name, or a file; empty when there is none.
    pub icon: String,
    pub from: From,
    /// The entry, shortcut, bundle or file it was read from.
    pub path: PathBuf,
    /// What else it offers: "New Private Window".
    pub actions: Vec<Action>,
    start: Start,
}

/// Where an application came from: shown beside it, and a program file is
/// asked about before it first runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// Installed with the system's own packages, or with an installer.
    Installed,
    Flatpak,
    Snap,
    /// The Microsoft Store, or another packaged Windows app.
    Store,
    /// A program file somewhere on a disk, installed by nothing.
    Portable,
}

impl From {
    /// The word the faces translate.
    pub fn msgid(self) -> &'static str {
        match self {
            From::Installed => "Application",
            From::Flatpak => "Flatpak",
            From::Snap => "Snap",
            From::Store => "Store app",
            From::Portable => "Portable",
        }
    }
}

/// One of an application's own actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    start: Start,
}

/// How it is started: kept to this crate, which alone knows each system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Start {
    /// A command line, already split; in a terminal when it has no window.
    #[cfg_attr(
        not(all(unix, not(any(target_os = "macos", target_os = "android")))),
        allow(dead_code)
    )]
    Words { words: Vec<String>, terminal: bool },
    /// A file the system starts as a double-click would: a program, a
    /// shortcut, a bundle. In its own folder.
    File(PathBuf),
    /// A packaged Windows app, by its AUMID; an Android activity, as
    /// `package/class`.
    #[cfg_attr(not(any(windows, target_os = "android")), allow(dead_code))]
    Packaged(String),
}

/// The applications the system lists, in no particular order. Reads the disk
/// (and on Windows the shell) each time: ask once, off the drawing thread.
pub fn installed() -> Vec<App> {
    os::installed()
}

/// When each application was first installed, in seconds since the epoch,
/// by its package: the order a phone lists them in when asked for the
/// newest. Only Android keeps it; elsewhere empty.
pub fn first_installed() -> std::collections::HashMap<String, i64> {
    #[cfg(target_os = "android")]
    {
        os::first_installed()
    }
    #[cfg(not(target_os = "android"))]
    {
        std::collections::HashMap::new()
    }
}

/// The folders whose change means [`installed`] is worth reading again.
pub fn watched() -> Vec<PathBuf> {
    os::watched()
}

/// When [`installed`] was read, and how its folders looked then: a face kept
/// open all day still finds what was installed this afternoon.
#[derive(Debug, Clone)]
pub struct Freshness {
    at: std::time::Instant,
    folders: Vec<Option<std::time::SystemTime>>,
}

impl Freshness {
    /// Taken just before a reading.
    pub fn now() -> Freshness {
        Freshness {
            at: std::time::Instant::now(),
            folders: folder_times(),
        }
    }

    /// A folder changed since, or five minutes went by: the shell's own list
    /// on Windows changes without a folder saying so.
    pub fn stale(&self) -> bool {
        self.at.elapsed() > std::time::Duration::from_secs(300) || folder_times() != self.folders
    }
}

fn folder_times() -> Vec<Option<std::time::SystemTime>> {
    watched()
        .iter()
        .map(|d| std::fs::metadata(d).and_then(|m| m.modified()).ok())
        .collect()
}

/// A program file read as an application, when it is one this system runs:
/// an AppImage or a file with the execute bit, an `.exe`, an `.app`.
pub fn portable(path: &Path) -> Option<App> {
    let file = path.file_name()?.to_string_lossy().into_owned();
    if !os::runs(path, &file) {
        return None;
    }
    let name = tidy_name(&file);
    let mut also = vec![file.clone()];
    if let Some(described) = os::described(path).filter(|d| !d.is_empty() && *d != name) {
        also.push(described);
    }
    Some(App {
        id: path.to_string_lossy().into_owned(),
        name,
        generic: String::new(),
        also,
        icon: String::new(),
        from: From::Portable,
        path: path.to_path_buf(),
        actions: Vec::new(),
        start: Start::File(path.to_path_buf()),
    })
}

/// Start it, spawned and forgotten: its own process, in its own scope where
/// the system has them, so closing Scour leaves it running.
pub fn start(app: &App) -> std::io::Result<()> {
    os::start(&app.start, &app.id)
}

/// Android: the system's page about it — storage, permissions, force stop.
#[cfg(target_os = "android")]
pub fn details(app: &App) -> std::io::Result<()> {
    os::details(&app.start)
}

/// Android: the system asks whether to remove it.
#[cfg(target_os = "android")]
pub fn uninstall(app: &App) -> std::io::Result<()> {
    os::uninstall(&app.start)
}

/// Android: its own shortcuts as actions, started by [`start_action`];
/// `None` while Scour is not the home app, to which alone they are given.
#[cfg(target_os = "android")]
pub fn shortcuts(app: &App) -> Option<Vec<Action>> {
    os::shortcuts(&app.start)
}

/// Android: its manifest declares shortcuts, known without being the home
/// app.
#[cfg(target_os = "android")]
pub fn declares_shortcuts(app: &App) -> bool {
    os::declares_shortcuts(&app.start)
}

/// Android: the activities that answer an intent, as `package/class`.
#[cfg(target_os = "android")]
pub fn answering(action: &str, data: &str, category: &str) -> Vec<String> {
    os::answering(action, data, category)
}

/// The tile an old-style icon is drawn on, as ARGB, from the icon's own
/// pixels: dark under a light glyph, light under the rest, so a white glyph
/// made for a dark ground is seen.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn tile(argb: &[i32]) -> u32 {
    const LIGHT: u32 = 0xFFF0_EFEB;
    const DARK: u32 = 0xFF3F_3E37;
    let (mut sum, mut n) = (0.0_f64, 0_u32);
    for &p in argb {
        let p = p as u32;
        if p >> 24 < 128 {
            continue;
        }
        let channel = |shift: u32| f64::from((p >> shift) & 0xFF) / 255.0;
        sum += 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0);
        n += 1;
    }
    if n > 0 && sum / f64::from(n) > 0.75 { DARK } else { LIGHT }
}

/// Start one of its actions.
pub fn start_action(app: &App, action: &Action) -> std::io::Result<()> {
    os::start(&action.start, &app.id)
}

/// A program file's name as a person says it: `Krita-5.2.2-x86_64.AppImage`
/// is Krita, `obsidian_1.4.16.exe` is obsidian. The version and the machine
/// it was built for go; a name that is all version is kept whole.
pub fn tidy_name(file: &str) -> String {
    let lower = file.to_ascii_lowercase();
    let stem = [".appimage", ".exe", ".app"]
        .iter()
        .find(|e| lower.ends_with(*e) && lower.len() > e.len())
        .map_or(file, |e| &file[..file.len() - e.len()]);
    let cut = stem.char_indices().find(|&(i, c)| {
        i > 0
            && matches!(c, '-' | '_' | ' ' | '.')
            && stem[i + 1..]
                .chars()
                .next()
                .is_some_and(|n| n.is_ascii_digit() || n == 'v' && version_after_v(&stem[i + 2..]))
    });
    let name = cut.map_or(stem, |(i, _)| &stem[..i]);
    let name = name.trim_matches(|c: char| matches!(c, '-' | '_' | ' ' | '.'));
    if name.is_empty() {
        stem.to_owned()
    } else {
        name.to_owned()
    }
}

fn version_after_v(rest: &str) -> bool {
    rest.chars().next().is_some_and(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests;
