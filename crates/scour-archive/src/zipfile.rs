//! Zip, through the `zip` crate: the central directory for the listing, each
//! member inflated as it is read.

use crate::member::{from_wall, tidy, unix_seconds};
use crate::open::Visit;
use crate::{Error, Member};
use std::fs::File;
use std::path::Path;
use zip::ZipArchive;
use zip::extra_fields::ExtraField;
use zip::result::ZipError;

pub(crate) fn list(path: &Path) -> Result<Vec<Member>, Error> {
    let mut zip = ZipArchive::new(File::open(path)?).map_err(fault)?;
    (0..zip.len()).map(|i| member(&mut zip, i)).collect()
}

pub(crate) fn visit(path: &Path, visitor: &mut dyn Visit) -> Result<(), Error> {
    let mut zip = ZipArchive::new(File::open(path)?).map_err(fault)?;
    for i in 0..zip.len() {
        let member = member(&mut zip, i)?;
        match visitor.wants(&member) {
            None => break,
            Some(false) => continue,
            Some(true) if member.encrypted => return Err(Error::Encrypted),
            Some(true) => {
                let mut content = zip.by_index(i).map_err(fault)?;
                visitor.read(&member, &mut content)?;
            }
        }
    }
    Ok(())
}

fn member(zip: &mut ZipArchive<File>, i: usize) -> Result<Member, Error> {
    let file = zip.by_index_raw(i).map_err(fault)?;
    let name = file.name().map_err(fault)?;
    Ok(Member {
        path: tidy(&name),
        dir: file.is_dir(),
        size: file.size(),
        packed: Some(file.compressed_size()),
        // The extended timestamp is UTC; the MS-DOS one the maker's wall clock.
        modified: file
            .extra_data_fields()
            .find_map(|f| match f {
                ExtraField::ExtendedTimestamp(t) => t.mod_time(),
                _ => None,
            })
            .map(i64::from)
            .or_else(|| {
                file.last_modified().map(|t| {
                    let (y, mo, d) = (
                        i64::from(t.year()),
                        u32::from(t.month()),
                        u32::from(t.day()),
                    );
                    from_wall(unix_seconds(
                        y,
                        mo,
                        d,
                        u32::from(t.hour()),
                        u32::from(t.minute()),
                        u32::from(t.second()),
                    ))
                })
            }),
        encrypted: file.encrypted(),
    })
}

pub(crate) fn fault(e: ZipError) -> Error {
    match e {
        ZipError::Io(e) => Error::Io(e),
        ZipError::InvalidPassword => Error::Encrypted,
        ZipError::UnsupportedArchive(what) if what.contains("assword") => Error::Encrypted,
        ZipError::UnsupportedArchive(_) => Error::Unsupported("zip method"),
        e => Error::Broken(e.to_string()),
    }
}
