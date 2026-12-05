//! Where a member lands when unpacked: inside the chosen folder, or nowhere.

use crate::Error;
use std::path::{Path, PathBuf};

/// `into` joined with a member's path, refused when a part climbs out (`..`)
/// or the path names nothing.
pub(crate) fn landing(into: &Path, member: &str) -> Result<PathBuf, Error> {
    let mut at = into.to_path_buf();
    let mut parts = 0;
    for part in member.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(Error::Unsafe(member.to_owned())),
            _ if part.contains('\0') || (cfg!(windows) && part.contains(':')) => {
                return Err(Error::Unsafe(member.to_owned()));
            }
            _ => {
                at.push(part);
                parts += 1;
            }
        }
    }
    if parts == 0 {
        return Err(Error::Unsafe(member.to_owned()));
    }
    Ok(at)
}

/// `path` itself when free, else the first of `name (2).ext`, `name (3).ext`… that is.
pub(crate) fn free(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_that_climbs_out_is_refused() {
        let into = Path::new("/tmp/out");
        assert!(matches!(landing(into, "../evil"), Err(Error::Unsafe(_))));
        assert!(matches!(
            landing(into, "a/../../evil"),
            Err(Error::Unsafe(_))
        ));
        assert!(matches!(landing(into, ""), Err(Error::Unsafe(_))));
        assert_eq!(
            landing(into, "/etc/passwd").unwrap(),
            into.join("etc/passwd")
        );
        assert_eq!(landing(into, "a/./b").unwrap(), into.join("a/b"));
    }
}
