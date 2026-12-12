//! RAR, through RARLAB's own reader. A member is read whole into memory
//! before it is handed on: the library writes to paths, not to streams.

use crate::member::{dos_seconds, tidy};
use crate::open::Visit;
use crate::{Error, Member};
use std::path::Path;
use unrar::{Archive, FileHeader};

pub(crate) fn list(path: &Path) -> Result<Vec<Member>, Error> {
    let listing = Archive::new(path).open_for_listing().map_err(fault)?;
    listing
        .map(|h| h.map(|h| member(&h)).map_err(fault))
        .collect()
}

pub(crate) fn visit(path: &Path, visitor: &mut dyn Visit) -> Result<(), Error> {
    let mut archive = Archive::new(path).open_for_processing().map_err(fault)?;
    while let Some(at) = archive.read_header().map_err(fault)? {
        let member = member(at.entry());
        archive = match visitor.wants(&member) {
            None => break,
            Some(false) => at.skip().map_err(fault)?,
            Some(true) if member.encrypted => return Err(Error::Encrypted),
            Some(true) if member.dir => {
                visitor.read(&member, &mut std::io::empty())?;
                at.skip().map_err(fault)?
            }
            Some(true) => {
                let (bytes, next) = at.read().map_err(fault)?;
                visitor.read(&member, &mut bytes.as_slice())?;
                next
            }
        };
    }
    Ok(())
}

fn member(h: &FileHeader) -> Member {
    Member {
        path: tidy(&h.filename.to_string_lossy()),
        dir: h.is_directory(),
        size: h.unpacked_size,
        packed: None,
        modified: dos_seconds(h.file_time),
        encrypted: h.is_encrypted(),
    }
}

fn fault(e: unrar::error::UnrarError) -> Error {
    let text = e.to_string();
    if text.contains("assword") {
        Error::Encrypted
    } else {
        Error::Broken(text)
    }
}
