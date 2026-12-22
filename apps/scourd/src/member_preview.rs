//! Fenced `Stat`, `Preview` and `Flow` resolution for virtual `.zip` members
//! (`archive.zip!/inner/path`). Enforces the configured uncompressed size limit
//! before unpacking and uses [`ScopedMember`] so zero files remain after a call.

use scour_core::path::{split_archive_member, to_path};
use scour_core::{Entry, EntryId, Error, Meta, Result};
use scour_engine::Engine;
use scour_extract::member::{
    MemberError, ScopedMember, ScopedOutcome, scoped_member_with_stat, stat_member,
};

/// Resolution of a virtual `.zip` member for `Request::Preview` or `Request::Flow`.
pub enum Outcome {
    Dir,
    TooLarge { size: u64, limit: u64 },
    File(Entry, ScopedMember),
}

/// Resolve `Request::Stat` when `path` names a member inside a `.zip` archive.
pub fn stat(engine: &Engine, path: &str) -> Option<Result<Entry>> {
    let (archive, inner) = split_archive_member(path)?;
    Some(stat_fenced(engine, path, archive, inner))
}

/// Resolve `Request::Preview` / `Request::Flow` into an ephemeral [`ScopedMember`]
/// bounded by `max_bytes`, unlinked automatically on drop.
pub fn scoped(engine: &Engine, max_bytes: u64, path: &str) -> Option<Result<Outcome>> {
    let (archive, inner) = split_archive_member(path)?;
    Some(scoped_fenced(engine, max_bytes, path, archive, inner))
}

fn stat_fenced(engine: &Engine, full: &str, archive: &str, inner: &str) -> Result<Entry> {
    let arch_entry = engine.stat(archive)?;
    if arch_entry.is_dir {
        return Err(Error::NotFound {
            path: full.to_owned(),
        });
    }
    let Ok(_as) = crate::as_owner::for_a_read() else {
        return Err(Error::PermissionDenied {
            path: full.to_owned(),
        });
    };
    let arch_os = to_path(&arch_entry.path);
    let ms = stat_member(&arch_os, inner).ok_or_else(|| Error::NotFound {
        path: full.to_owned(),
    })?;
    Ok(build_entry(arch_entry, full, ms))
}

fn scoped_fenced(
    engine: &Engine,
    max_bytes: u64,
    full: &str,
    archive: &str,
    inner: &str,
) -> Result<Outcome> {
    let arch_entry = engine.stat(archive)?;
    if arch_entry.is_dir {
        return Err(Error::NotFound {
            path: full.to_owned(),
        });
    }
    let Ok(_as) = crate::as_owner::for_a_read() else {
        return Err(Error::PermissionDenied {
            path: full.to_owned(),
        });
    };
    let arch_os = to_path(&arch_entry.path);
    match scoped_member_with_stat(&arch_os, inner, max_bytes, None) {
        Ok(ScopedOutcome::Dir(_)) => Ok(Outcome::Dir),
        Ok(ScopedOutcome::File(ms, guard)) => {
            Ok(Outcome::File(build_entry(arch_entry, full, ms), guard))
        }
        Err(MemberError::NotFound) => Err(Error::NotFound {
            path: full.to_owned(),
        }),
        Err(MemberError::TooLarge { size, limit }) => Ok(Outcome::TooLarge { size, limit }),
        Err(_) => Err(Error::unsupported(
            "cannot unpack this archive entry for preview",
        )),
    }
}

fn build_entry(arch: Entry, full: &str, ms: scour_extract::member::MemberStat) -> Entry {
    let mtime = scour_extract::zip::modified_unix(ms.modified_dos).unwrap_or(arch.meta.mtime);
    let mode = if ms.is_dir { 0o040755 } else { 0o100644 };
    Entry {
        id: EntryId::path_hash(arch.id.source, full),
        path: full.to_owned(),
        is_dir: ms.is_dir,
        meta: Meta {
            size: if ms.is_dir { 0 } else { ms.uncomp_size as i64 },
            mtime,
            ctime: mtime,
            atime: mtime,
            mode,
            disk: if ms.is_dir { 0 } else { ms.comp_size as i64 },
            items: -1,
            links: 1,
            ..Meta::UNKNOWN
        },
    }
}
