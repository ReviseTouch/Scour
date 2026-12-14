//! Tar, plain or packed: header by header from the start. Files and folders
//! only; links and devices are left out, listed and unpacked alike.

use crate::format::unpacked;
use crate::member::tidy;
use crate::open::Visit;
use crate::{Error, Member, Packing};
use std::fs::File;
use std::path::Path;

pub(crate) fn list(path: &Path, packing: Packing) -> Result<Vec<Member>, Error> {
    let mut all = Vec::new();
    visit(path, packing, &mut Listing(&mut all))?;
    Ok(all)
}

pub(crate) fn visit(path: &Path, packing: Packing, visitor: &mut dyn Visit) -> Result<(), Error> {
    let mut tar = tar::Archive::new(unpacked(File::open(path)?, packing)?);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let member = Member {
            path: tidy(&String::from_utf8_lossy(&entry.path_bytes())),
            dir: kind.is_dir(),
            size: entry.header().size().unwrap_or(0),
            packed: None,
            modified: entry
                .header()
                .mtime()
                .ok()
                .and_then(|t| i64::try_from(t).ok()),
            encrypted: false,
        };
        match visitor.wants(&member) {
            None => break,
            Some(false) => {}
            Some(true) => visitor.read(&member, &mut entry)?,
        }
    }
    Ok(())
}

/// Takes every member's description and none of its bytes.
pub(crate) struct Listing<'a>(pub(crate) &'a mut Vec<Member>);

impl Visit for Listing<'_> {
    fn wants(&mut self, member: &Member) -> Option<bool> {
        if self.0.len() >= 50_000 {
            return None;
        }
        self.0.push(member.clone());
        Some(false)
    }

    fn read(&mut self, _: &Member, _: &mut dyn std::io::Read) -> Result<(), Error> {
        Ok(())
    }
}
