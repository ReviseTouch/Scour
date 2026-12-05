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
