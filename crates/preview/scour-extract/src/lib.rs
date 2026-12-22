//! The text inside a file. A ZIP's directory and entries read under bounds,
//! an entry inflated, XML made plain, RTF read through its code page, and a
//! document's text part by part — one reader for everything that searches
//! or shows what is inside a file.

mod access;
mod array;
mod codepage;
pub mod compound;
mod dbase;
mod disk;
mod document;
mod inflate;
mod listing;
mod mailbox;
pub mod member;
mod normal;
mod package;
mod rtf;
mod sqlite;
mod strings;
mod udf;
pub mod wire;
mod xml;
pub mod zip;

pub use codepage::*;
pub use dbase::{dbase, dbase_words, is_dbase};
pub use document::*;
pub use inflate::*;
pub use listing::{
    MOST_ENTRIES, bytes as size, cell, entries_of, format_of, gunzip, listing, listing_by_bytes,
    listing_of, lists, opens, sheet, unix_time as utc, unpacked, width_of,
};
pub use normal::*;
pub use rtf::*;
pub use sqlite::{database, words as database_words, words_of_file as database_words_of_file};
pub use strings::strings;
pub use xml::*;
