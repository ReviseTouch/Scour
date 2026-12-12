//! 7z, through `sevenz-rust2` with LZMA and LZMA2 only: the headers for the
//! listing; a solid block is unpacked through to the members wanted.

use crate::member::tidy;
use crate::open::Visit;
use crate::{Error, Member};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, Password};
use std::path::Path;
use std::time::UNIX_EPOCH;

pub(crate) fn list(path: &Path) -> Result<Vec<Member>, Error> {
    let reader = ArchiveReader::open(path, Password::empty()).map_err(fault)?;
    Ok(reader
        .archive()
        .files
        .iter()
        .filter(|e| !e.is_anti_item)
        .map(member)
        .collect())
}

pub(crate) fn visit(path: &Path, visitor: &mut dyn Visit) -> Result<(), Error> {
    let mut reader = ArchiveReader::open(path, Password::empty()).map_err(fault)?;
    let mut failed = None;
    let walked = reader.for_each_entries(|entry, content| {
        let member = member(entry);
        let wants = if entry.is_anti_item {
            Some(false)
        } else {
            visitor.wants(&member)
        };
        match wants {
            None => Ok(false),
            Some(false) => Ok(true),
            Some(true) => match visitor.read(&member, content) {
                Ok(()) => Ok(true),
                Err(e) => {
                    failed = Some(e);
                    Ok(false)
                }
            },
        }
    });
    match failed {
        Some(e) => Err(e),
        None => walked.map_err(fault),
    }
}

fn member(entry: &ArchiveEntry) -> Member {
    let modified = entry.has_last_modified_date.then(|| {
        let at: std::time::SystemTime = entry.last_modified_date.into();
        at.duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    });
    Member {
        path: tidy(&entry.name),
        dir: entry.is_directory,
        size: entry.size,
        packed: None,
        modified,
        encrypted: false,
    }
}

fn fault(e: sevenz_rust2::Error) -> Error {
    match e {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            Error::Encrypted
        }
        e => {
            let text = e.to_string();
            if text.contains("nsupported") {
                Error::Unsupported("7z method")
            } else {
                Error::Broken(text)
            }
        }
    }
}
