//! What the phone's system does for the window: where its files go, which
//! language it speaks, its disks and whether all files may be read, opening
//! an address or a file, sharing, the clipboard, a web search, and the one
//! request to the network — suggestions, when the person turned them on.
//!
//! On a phone through Java; on a desktop, stand-ins enough to see the face
//! work, never the live service's own folders.

use std::path::PathBuf;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;

#[cfg(not(target_os = "android"))]
mod desk;
#[cfg(not(target_os = "android"))]
pub use desk::*;

mod pixels;
pub use pixels::{
    Planes, Stored, iso6709, orientation_of_turn, rgba_of_yuv, sample_for, taken_said,
};

/// MediaStore's name for the volume `root` is the top of: the phone's own
/// storage, `/storage/emulated/<user>`, is `external_primary`; a card,
/// `/storage/<id>`, its id in lower case. `None` for anything else.
pub fn media_volume(root: &std::path::Path) -> Option<String> {
    let parts: Vec<&str> = root
        .to_str()?
        .trim_end_matches('/')
        .strip_prefix("/storage/")?
        .split('/')
        .collect();
    match parts.as_slice() {
        ["emulated", user] if !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit()) => {
            Some("external_primary".to_owned())
        }
        [id] if id.contains('-') && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') => {
            Some(id.to_ascii_lowercase())
        }
        _ => None,
    }
}

/// The notifications' counts as the listener writes them, `package\tcount`
/// a line; a line that is not one is skipped, as is a count of none.
pub fn bells_from(text: &str) -> std::collections::HashMap<String, u32> {
    text.lines()
        .filter_map(|line| {
            let (package, count) = line.split_once('\t')?;
            let count = count.trim().parse().ok().filter(|&n: &u32| n > 0)?;
            Some((package.trim().to_owned(), count))
        })
        .collect()
}

#[cfg(test)]
mod bells_tests {
    #[test]
    fn counts_are_read_by_package_and_what_is_not_one_is_skipped() {
        let read = super::bells_from("com.whatsapp\t3\norg.telegram\t0\nbroken\nmail\tmany\n");
        assert_eq!(read.len(), 1);
        assert_eq!(read.get("com.whatsapp"), Some(&3));
    }
}

#[cfg(test)]
mod volume_tests {
    use super::media_volume;
    use std::path::Path;

    #[test]
    fn a_volume_is_named_as_mediastore_names_it() {
        let name = |p: &str| media_volume(Path::new(p));
        assert_eq!(
            name("/storage/emulated/0").as_deref(),
            Some("external_primary")
        );
        assert_eq!(
            name("/storage/emulated/10/").as_deref(),
            Some("external_primary")
        );
        assert_eq!(name("/storage/1A2B-3C4D").as_deref(), Some("1a2b-3c4d"));
        // Under a volume, or beside one, is no volume's top.
        assert_eq!(name("/storage/emulated/0/DCIM"), None);
        assert_eq!(name("/storage/self"), None);
        assert_eq!(name("/home/hasan"), None);
    }
}

/// Another app asking for a file: a browser's upload, a mail's attachment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// `ACTION_OPEN_DOCUMENT`: the asking app may keep the file.
    pub document: bool,
    /// The media types it takes, as it named them: `image/*`,
    /// `application/pdf`; none, or `*/*`, for any.
    pub types: Vec<String>,
    /// More than one may be given.
    pub many: bool,
    /// The asking app's name, as the phone shows it; empty when not known.
    pub from: String,
}

/// Where a player sends a film's frames, from the decoder's thread.
pub type Frames = Box<dyn FnMut(Picture) + Send>;

/// A picture as the system drew it: straight RGBA, `width` pixels to a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What a file's picture is made from: a photo itself, a film's frame, a
/// song's cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Image,
    Video,
    Audio,
}

/// What a photo's EXIF says of how it was taken, each as written there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Taken {
    /// `2024:05:17 14:03:22`, EXIF's own way.
    pub when: String,
    pub make: String,
    pub model: String,
    /// Degrees, north and east positive.
    pub place: Option<(f64, f64)>,
    /// `f/1.8`, `1/120`, `ISO 100`, `26 mm`: what of them is there.
    pub aperture: String,
    pub exposure: String,
    pub iso: String,
    pub focal: String,
}

/// What a film says of itself through the system's reader.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Played {
    pub millis: u64,
    pub width: u32,
    pub height: u32,
    /// Clockwise degrees it is shown turned.
    pub turn: u32,
    pub frames_per_second: f32,
    pub bits_per_second: u64,
    /// `20240517T140322.000Z`, as the container writes it.
    pub when: String,
    pub place: Option<(f64, f64)>,
}

/// A word found on a PDF's page: its boxes as shares of the page — left,
/// top, right, bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct PageFind {
    pub page: u32,
    pub boxes: Vec<[f32; 4]>,
}

/// A disk a person would name: the phone's own storage, a card, a stick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// As the system says it, in the person's language.
    pub label: String,
    pub path: PathBuf,
    pub removable: bool,
}

/// One person in the phone's address book, joined from every account that
/// holds them, as the system's own contacts app joins them. Read only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contact {
    /// The joined contact's `_ID` and lookup key: how it is opened in the
    /// contacts app, which a key keeps finding after a re-join.
    pub id: i64,
    pub lookup: String,
    pub name: String,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    pub companies: Vec<String>,
    /// Every account a part of it came from, each once.
    pub accounts: Vec<Account>,
    pub starred: bool,
    /// What each of `phones` is, in their order.
    pub phone_kinds: Vec<NumberKind>,
    /// The number marked as the one to call, an index into `phones`: the
    /// default for the whole contact (`IS_SUPER_PRIMARY`), else for its part
    /// (`IS_PRIMARY`).
    pub primary: Option<usize>,
}

/// A call in the phone's call log, read only: what the missed calls still
/// waiting are told from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Call {
    /// As the log keeps it; empty when the caller gave none.
    pub number: String,
    /// The name the phone app kept with the call (`CACHED_NAME`), if any.
    pub name: String,
    /// When, in milliseconds since 1970.
    pub at: i64,
    /// `Calls.TYPE`: 1 answered, 2 made, 3 missed, 5 turned down, 6
    /// blocked, 7 answered elsewhere.
    pub kind: u32,
    /// Not yet seen in the phone app (`Calls.NEW`).
    pub new: bool,
    /// The caller let their number be shown (`PRESENTATION_ALLOWED`).
    pub shown: bool,
}

/// A message received and not yet read, as the phone keeps it: who sent it
/// and when — never its words. What the messages waiting are told from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    /// The sender's address: a number, or a name a sender gives itself
    /// (a bank's, an operator's).
    pub from: String,
    /// When, in milliseconds since 1970.
    pub at: i64,
}

/// What a number is, as the address book writes it: `Phone.TYPE` (1 home,
/// 2 mobile, 3 work, 7 other, 12 main, 17 work mobile…; 0 a label of its
/// own) and that label.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NumberKind {
    pub kind: u32,
    pub label: String,
}

/// Where a contact came from: `RawContacts.ACCOUNT_TYPE` and `ACCOUNT_NAME`
/// — `com.google` and an address, `com.whatsapp` and a number. Both empty
/// for one kept on the phone alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Account {
    pub kind: String,
    pub name: String,
}

/// An account type as the system names it: the app that adds such accounts
/// and its label for them, from `AccountManager.getAuthenticatorTypes`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authenticator {
    pub kind: String,
    pub label: String,
    pub package: String,
}
