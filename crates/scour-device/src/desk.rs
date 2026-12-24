//! The desktop's stand-ins, for `scour-phone`: never the live service's own
//! folders, so a look at the phone's face changes nothing of the desktop's.

use crate::Volume;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `SCOUR_PHONE_HOME`, or a folder of its own under the temporary one.
pub fn home() -> PathBuf {
    std::env::var_os("SCOUR_PHONE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("scour-phone"))
}

/// `SCOUR_LANG`, then the locale's variables in POSIX order.
pub fn language() -> String {
    ["SCOUR_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.trim().is_empty() && v != "C" && v != "POSIX")
        .unwrap_or_default()
}

/// Where the bin keeps what it holds.
pub fn bin_home() -> PathBuf {
    home().join("bin")
}

/// Where the app's own programs are: beside this one.
/// No system count of a volume's changes off a phone.
pub fn media_generation(_root: &Path) -> Option<u64> {
    None
}

/// A desktop keeps its pictures in its own shared cache.
pub fn webp(_picture: &crate::Picture) -> Option<Vec<u8>> {
    None
}

/// A desktop keeps its pictures in its own shared cache.
pub fn unwebp(_bytes: &[u8]) -> Option<crate::Picture> {
    None
}

pub fn programs() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// The system's picture of a file: none on a desktop, where the window
/// draws its own.
pub fn picture_of(_path: &Path, _media: crate::Media, _edge: u32) -> Option<crate::Picture> {
    None
}

/// How many pages a PDF has: unknown on a desktop.
pub fn pdf_pages(_path: &Path) -> Option<u32> {
    None
}

/// A PDF's page drawn `width` pixels wide: not on a desktop.
pub fn pdf_page(_path: &Path, _page: u32, _width: u32) -> Option<crate::Picture> {
    None
}

/// A photo's stored size and turn: the window reads its own on a desktop.
pub fn stored(_path: &Path) -> Option<crate::Stored> {
    None
}

/// A stretch of a stored photo: not on a desktop.
pub fn picture_part(_path: &Path, _rect: [u32; 4], _sample: u32) -> Option<crate::Picture> {
    None
}

/// A film's frame: not on a desktop.
pub fn frame_at(_path: &Path, _millis: u64, _edge: u32) -> Option<crate::Picture> {
    None
}

/// What a film's container says: not read on a desktop.
pub fn played(_path: &Path) -> Option<crate::Played> {
    None
}

/// What a photo's EXIF says: not read on a desktop.
pub fn taken(_path: &Path) -> Option<crate::Taken> {
    None
}

/// A PDF's page sizes: unknown on a desktop.
pub fn pdf_sizes(_path: &Path, _most: u32) -> Vec<(f32, f32)> {
    Vec::new()
}

/// A stretch of a PDF's page: not on a desktop.
pub fn pdf_part(_path: &Path, _page: u32, _part: [f32; 4], _width: u32) -> Option<crate::Picture> {
    None
}

/// A PDF's words on its pages: not searched on a desktop.
pub fn pdf_finds(_path: &Path, _words: &[String], _most: u32) -> Vec<crate::PageFind> {
    Vec::new()
}

/// A window on a desktop is not turned.
pub fn set_landscape(_on: bool) {}

/// Nor turns with the desk.
pub fn set_turning(_how: &str) {}

/// A desktop has no Java to collect.
pub fn collect() {}

/// The counts a desktop look shows: `bells.tsv` in the stand-in home, an
/// application's id and its count a line. No file, not allowed.
fn bells_file() -> PathBuf {
    home().join("bells.tsv")
}

/// Nothing is told on a desktop: the file is read at each look.
pub fn on_bells(_f: impl Fn() + Send + Sync + 'static) {}

pub fn bells() -> std::collections::HashMap<String, u32> {
    crate::bells_from(&std::fs::read_to_string(bells_file()).unwrap_or_default())
}

pub fn bells_allowed() -> bool {
    bells_file().is_file()
}

pub fn want_bells() {}

pub fn ask_bells() -> io::Result<()> {
    eprintln!("scour-phone: asked to allow the notifications' counts");
    Ok(())
}

/// The messages the messaging app's notifications count: `texted.txt` in
/// the stand-in home, a number.
pub fn texts_waiting() -> u32 {
    std::fs::read_to_string(home().join("texted.txt"))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// The missed calls the phone app's notifications count: `missed.txt` in
/// the stand-in home, a number.
pub fn missed_waiting() -> u32 {
    std::fs::read_to_string(home().join("missed.txt"))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// A desktop's window is always the one asked about.
pub fn in_front() -> bool {
    true
}

/// The system's player: none on a desktop, where the window plays its own.
#[derive(Debug)]
pub struct Player;

impl Player {
    pub fn open(_path: &Path, _frames: Option<crate::Frames>, _edge: u32) -> io::Result<Player> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub fn play(&self) {}
    pub fn pause(&self) {}
    pub fn seek(&self, _millis: u64) {}
    pub fn mute(&self, _on: bool) {}
    pub fn position(&self) -> u64 {
        0
    }
    pub fn length(&self) -> u64 {
        0
    }
    pub fn playing(&self) -> bool {
        false
    }
    pub fn set_edge(&self, _edge: u32) {}
    pub fn frames(&self) -> u64 {
        0
    }
}

/// Where members opened out of archives are written.
pub fn cache() -> PathBuf {
    home().join("cache")
}

/// The home folder and the root, standing in for a phone's storage and card;
/// `SCOUR_PHONE_STORAGE`, a folder standing in for the storage alone.
pub fn volumes() -> Vec<Volume> {
    if let Some(dir) = std::env::var_os("SCOUR_PHONE_STORAGE") {
        return vec![Volume {
            label: "Phone".into(),
            path: PathBuf::from(dir),
            removable: false,
        }];
    }
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        out.push(Volume {
            label: "~".into(),
            path: PathBuf::from(home),
            removable: false,
        });
    }
    out.push(Volume {
        label: "/".into(),
        path: PathBuf::from("/"),
        removable: true,
    });
    out
}

/// A desktop asks no permission to read.
pub fn all_files() -> bool {
    true
}

pub fn ask_all_files() -> io::Result<()> {
    Ok(())
}

pub fn open_file(path: &Path) -> io::Result<()> {
    open(&path.to_string_lossy())
}

/// A desktop's opener has no chooser to show: the file opens as it would.
pub fn open_with(path: &Path, _title: &str) -> io::Result<()> {
    open_file(path)
}

pub fn share(paths: &[PathBuf]) -> io::Result<()> {
    eprintln!("scour-phone: shared {paths:?}");
    Ok(())
}

/// Nothing to tell: a desktop has no gallery to agree.
pub fn scanned(_: &[PathBuf]) {}

/// A desktop is never asked for a file by another app; `SCOUR_PHONE_PICK`
/// stands in for one, to see the picker: its types, `;` between them, and
/// ` many` after them when more than one may be given — `image/* many`.
pub fn asked() -> Option<crate::Asked> {
    let asked = std::env::var("SCOUR_PHONE_PICK").ok()?;
    let (types, many) = match asked.strip_suffix(" many") {
        Some(t) => (t, true),
        None => (asked.as_str(), false),
    };
    Some(crate::Asked {
        document: false,
        types: types
            .split(';')
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect(),
        many,
        from: "Chrome".into(),
    })
}

/// What a phone would give, said instead.
pub fn give(paths: &[PathBuf], _document: bool) -> io::Result<()> {
    println!("scour-phone: given {paths:?}");
    Ok(())
}

pub fn give_nothing() {
    println!("scour-phone: given nothing");
}

/// No table of media types on a desktop: the picker's own suffices.
pub fn extension_of(_mime: &str) -> Option<String> {
    None
}

pub fn open(url: &str) -> io::Result<()> {
    Command::new("xdg-open")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// The desktop has no search of its own to hand words to: the fallback
/// engine's page.
pub fn web_search(_words: &str, fallback: &str) -> io::Result<()> {
    open(fallback)
}

/// A desktop's keyboard has no word in progress to start over.
pub fn restart_input() {}

/// A desktop window has no start screen to keep.
pub fn drawn() {}

/// A desktop has no activity to tell of.
pub fn set_activity(_: impl Fn() -> *mut std::ffi::c_void + Send + Sync + 'static) {}

pub fn copy(text: &str) -> io::Result<()> {
    eprintln!("scour-phone: copied {text:?}");
    Ok(())
}

pub fn fetch(url: &str) -> io::Result<Vec<u8>> {
    let out = Command::new("curl")
        .args(["-sfL", "--max-time", "3", "--", url])
        .stderr(Stdio::null())
        .output()?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(io::Error::other("curl failed"))
    }
}

/// The address book a desktop look shows: `contacts.tsv` in the stand-in
/// home, one person a line — name, then numbers, addresses, companies and
/// `type=name` accounts, each list cut at `;`, then `1` for a starred one.
/// No file, no permission.
fn book() -> PathBuf {
    home().join("contacts.tsv")
}

pub fn contacts_allowed() -> bool {
    book().is_file()
}

pub fn ask_contacts() -> io::Result<()> {
    eprintln!("scour-phone: asked to read contacts");
    Ok(())
}

pub fn may_ask_contacts_again() -> bool {
    true
}

pub fn app_settings() -> io::Result<()> {
    eprintln!("scour-phone: the app's settings");
    Ok(())
}

pub fn contacts() -> io::Result<Vec<crate::Contact>> {
    let text = std::fs::read_to_string(book())?;
    let list = |s: Option<&str>| -> Vec<String> {
        s.unwrap_or("")
            .split(';')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
            .collect()
    };
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .enumerate()
        .map(|(i, l)| {
            let mut f = l.split('\t');
            let name = f.next().unwrap_or("").to_owned();
            let (phones, emails, companies) = (list(f.next()), list(f.next()), list(f.next()));
            let accounts = list(f.next())
                .into_iter()
                .map(|a| {
                    let (kind, name) = a.split_once('=').unwrap_or((a.as_str(), ""));
                    crate::Account {
                        kind: kind.to_owned(),
                        name: name.to_owned(),
                    }
                })
                .collect();
            crate::Contact {
                id: i as i64 + 1,
                lookup: format!("desk{i}"),
                name,
                phones,
                emails,
                companies,
                accounts,
                starred: f.next().is_some_and(|s| s.trim() == "1"),
                phone_kinds: Vec::new(),
                primary: None,
            }
        })
        .collect())
}

/// The call log a desktop look shows: `calls.tsv` in the stand-in home, a
/// call a line — number, name, minutes ago, kind (3 missed), `1` when not
/// yet seen. No file, no permission.
fn call_log() -> PathBuf {
    home().join("calls.tsv")
}

pub fn calls_allowed() -> bool {
    call_log().is_file()
}

pub fn ask_calls() -> io::Result<()> {
    eprintln!("scour-phone: asked to read the call log");
    Ok(())
}

pub fn may_ask_calls_again() -> bool {
    true
}

pub fn calls(since: i64) -> io::Result<Vec<crate::Call>> {
    let text = std::fs::read_to_string(call_log())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t');
            let number = f.next().unwrap_or("").trim().to_owned();
            let name = f.next().unwrap_or("").trim().to_owned();
            let ago: i64 = f.next().and_then(|m| m.trim().parse().ok()).unwrap_or(0);
            crate::Call {
                shown: !number.is_empty(),
                number,
                name,
                at: now - ago * 60_000,
                kind: f.next().and_then(|k| k.trim().parse().ok()).unwrap_or(3),
                new: f.next().is_some_and(|n| n.trim() == "1"),
            }
        })
        .filter(|c| c.at >= since)
        .collect())
}

pub fn open_calls() -> io::Result<()> {
    eprintln!("scour-phone: the call log");
    Ok(())
}

/// The messages not yet read a desktop look shows: `texts.tsv` in the
/// stand-in home, a message a line — sender, minutes ago. No file, no
/// permission.
fn inbox() -> PathBuf {
    home().join("texts.tsv")
}

pub fn texts_allowed() -> bool {
    inbox().is_file()
}

pub fn ask_texts() -> io::Result<()> {
    eprintln!("scour-phone: asked to read the messages' senders");
    Ok(())
}

pub fn may_ask_texts_again() -> bool {
    true
}

pub fn unread_texts(since: i64) -> io::Result<Vec<crate::Text>> {
    let text = std::fs::read_to_string(inbox())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t');
            let from = f.next().unwrap_or("").trim().to_owned();
            let ago: i64 = f.next().and_then(|m| m.trim().parse().ok()).unwrap_or(0);
            crate::Text {
                from,
                at: now - ago * 60_000,
            }
        })
        .filter(|t| t.at >= since)
        .collect())
}

pub fn open_texts() -> io::Result<()> {
    eprintln!("scour-phone: the messaging app");
    Ok(())
}

pub fn authenticators() -> Vec<crate::Authenticator> {
    Vec::new()
}

pub fn dial(number: &str) -> io::Result<()> {
    eprintln!("scour-phone: dial {number}");
    Ok(())
}

pub fn send_to(address: &str) -> io::Result<()> {
    eprintln!("scour-phone: send to {address}");
    Ok(())
}

pub fn send_to_in(address: &str, package: &str) -> io::Result<()> {
    eprintln!("scour-phone: send to {address} in {package}");
    Ok(())
}

/// The phone's Download folder, played by one beside the app's home.
pub fn downloads() -> PathBuf {
    home().join("Download")
}

pub fn set_timer(seconds: u32) -> io::Result<()> {
    eprintln!("scour-phone: timer {seconds} s");
    Ok(())
}

pub fn open_settings(action: &str) -> io::Result<()> {
    eprintln!("scour-phone: settings {action}");
    Ok(())
}

pub fn open_contact(id: i64, lookup: &str) -> io::Result<()> {
    eprintln!("scour-phone: contact {id} {lookup}");
    Ok(())
}
