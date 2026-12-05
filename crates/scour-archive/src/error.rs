//! What can go wrong, typed: the faces word it.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// Not an archive this crate reads.
    NotAnArchive,
    /// An archive this build does not read: rar without the feature, or a
    /// packing method left out.
    Unsupported(&'static str),
    /// A password is needed.
    Encrypted,
    /// The reader's own account, for a log; not for a person.
    Broken(String),
    /// A member whose path would land outside the folder it is unpacked into.
    Unsafe(String),
    /// No member by that name.
    Missing(String),
    /// Stopped by the caller.
    Stopped,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NotAnArchive => f.write_str("not an archive"),
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
            Error::Encrypted => f.write_str("encrypted"),
            Error::Broken(why) => write!(f, "broken: {why}"),
            Error::Unsafe(path) => write!(f, "unsafe member path: {path}"),
            Error::Missing(path) => write!(f, "no member {path}"),
            Error::Stopped => f.write_str("stopped"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}
