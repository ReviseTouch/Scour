//! Fenced `Stat`, `Preview` and `Flow` resolution for virtual `.zip` members
//! (`archive.zip!/inner/path`). Enforces the configured uncompressed size limit
//! before unpacking and uses [`ScopedMember`] so zero files remain after a call.

use scour_core::path::{split_archive_member, to_path};
use scour_core::{Entry, EntryId, Error, Meta, Result};
use scour_engine::Engine;
use scour_extract::member::{MemberError, ScopedMember, scoped_member, stat_member};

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
    let Ok(_as) = crate::as_owner::for_a_read() else {
        return Err(Error::PermissionDenied {
            path: full.to_owned(),
        });
    };
    let arch_os = to_path(&arch_entry.path);
    let ms = stat_member(&arch_os, inner).ok_or_else(|| Error::NotFound {
        path: full.to_owned(),
    })?;
    let entry = build_entry(arch_entry, full, ms);
    if entry.is_dir {
        return Ok(Outcome::Dir);
    }
    if ms.uncomp_size > max_bytes {
        return Ok(Outcome::TooLarge {
            size: ms.uncomp_size,
            limit: max_bytes,
        });
    }
    match scoped_member(&arch_os, inner, max_bytes, None) {
        Ok(guard) => Ok(Outcome::File(entry, guard)),
        Err(MemberError::TooLarge { size, limit }) => Ok(Outcome::TooLarge { size, limit }),
        Err(_) => Err(Error::unsupported("cannot unpack this archive entry for preview")),
    }
}

fn build_entry(arch: Entry, full: &str, ms: scour_extract::member::MemberStat) -> Entry {
    let mtime = dos_to_unix(ms.modified_dos).unwrap_or(arch.meta.mtime);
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

fn dos_to_unix(modified: u32) -> Option<i64> {
    if modified == 0 {
        return None;
    }
    let date = (modified >> 16) as i64;
    let time = (modified & 0xffff) as i64;
    let year = ((date >> 9) & 0x7f) + 1980;
    let month = (date >> 5) & 0x0f;
    let day = date & 0x1f;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = ((time >> 11) & 0x1f) * 3600 + ((time >> 5) & 0x3f) * 60 + (time & 0x1f) * 2;
    Some(days * 86_400 + secs)
}
