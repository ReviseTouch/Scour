//! Archives: what one holds, one member read out, all of it unpacked, and a
//! zip made of files and folders. Zip, tar (plain or packed with gzip,
//! bzip2, xz or zstd), 7z, a single packed file, and rar when built with it.
//! Nothing in a member's name is trusted: a path that climbs out of the
//! folder it is unpacked into is refused.

mod error;
mod format;
mod making;
mod member;
mod open;
#[cfg(feature = "rar")]
mod rarfile;
mod safe;
mod sevenzip;
mod tarball;
mod zipfile;

pub use error::Error;
pub use format::{Format, Packing, format_of};
pub use making::make_zip;
pub use member::Member;
pub use open::{Progress, Unpacked, extract_all, extract_one, extract_selected, list};
