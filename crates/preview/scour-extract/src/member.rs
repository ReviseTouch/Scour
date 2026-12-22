//! Single-member metadata lookup, in-memory inflation, and zero-garbage
//! ephemeral staging (`XDG_RUNTIME_DIR` tmpfs where available) for previewing
//! entries inside `.zip` archives (`archive.zip!/inner/path`).

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::Decompress;

use crate::inflate_whole;
use crate::zip::{Entry, load_central, read_raw};

/// Default uncompressed byte limit for previewing a `.zip` member (`16 MiB`).
pub const DEFAULT_PREVIEW_MAX: u64 = 16 << 20;
/// Uncompressed ceiling when explicitly opening a `.zip` member in an external app.
pub const MAX_OPEN_BYTES: u64 = 256 << 20;

static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Why a `.zip` member could not be read or staged for preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberError {
    NotFound,
    Encrypted,
    TooLarge { size: u64, limit: u64 },
    Corrupt,
    Io,
}

/// Resolved metadata of a member or implicit folder inside a `.zip` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberStat {
    pub is_dir: bool,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub modified_dos: u32,
}

/// An ephemeral staged file that removes itself on drop.
#[derive(Debug)]
pub struct ScopedMember(PathBuf);

impl ScopedMember {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for ScopedMember {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for ScopedMember {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScopedMember {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Inspect `archive` Central Directory for `inner` (file or folder).
pub fn stat_member(archive: &Path, inner: &str) -> Option<MemberStat> {
    let md = std::fs::symlink_metadata(archive).ok()?;
    if !md.file_type().is_file() {
        return None;
    }
    let mut file = File::open(archive).ok()?;
    let len = md.len();
    let (cd, entries) = read_cd(&mut file, len)?;
    let clean = clean_inner(inner)?;
    stat_in_cd(&cd, &entries, clean)
}

fn stat_in_cd(cd: &[u8], entries: &[Entry], clean: &str) -> Option<MemberStat> {
    let target = target_bytes(clean);
    let mut dir_prefix = target.clone();
    dir_prefix.push(b'/');
    let lossy_dir_prefix = format!("{clean}/");
    let mut saw_child = false;
    for e in entries {
        let raw = e.name_in(cd);
        let (norm, is_dir) = norm_bytes(raw);
        if norm == target || (!clean.is_ascii() && String::from_utf8_lossy(&norm) == clean) {
            return Some(MemberStat {
                is_dir,
                comp_size: if is_dir { 0 } else { e.comp_size },
                uncomp_size: if is_dir { 0 } else { e.uncomp_size },
                modified_dos: e.modified,
            });
        }
        if norm.starts_with(&dir_prefix)
            || (!clean.is_ascii() && String::from_utf8_lossy(&norm).starts_with(&lossy_dir_prefix))
        {
            saw_child = true;
        }
    }
    saw_child.then_some(MemberStat {
        is_dir: true,
        comp_size: 0,
        uncomp_size: 0,
        modified_dos: 0,
    })
}

/// Inflate a `.zip` file member purely in memory, refusing entries above `max_bytes`
/// before reading or inflating compressed payload bytes.
pub fn read_member(archive: &Path, inner: &str, max_bytes: u64) -> Result<Vec<u8>, MemberError> {
    read_member_with_stat(archive, inner, max_bytes).map(|(_, bytes)| bytes)
}

/// Inspect and inflate a `.zip` member in a single Central Directory read.
pub fn read_member_with_stat(
    archive: &Path,
    inner: &str,
    max_bytes: u64,
) -> Result<(MemberStat, Vec<u8>), MemberError> {
    let clean = clean_inner(inner).ok_or(MemberError::NotFound)?;
    let md = std::fs::symlink_metadata(archive).map_err(|_| MemberError::Io)?;
    if !md.file_type().is_file() {
        return Err(MemberError::Io);
    }
    let mut file = File::open(archive).map_err(|_| MemberError::Io)?;
    let len = md.len();
    let (cd, entries) = read_cd(&mut file, len).ok_or(MemberError::Corrupt)?;
    let target = target_bytes(clean);
    let found = entries
        .iter()
        .find(|e| {
            let (norm, is_dir) = norm_bytes(e.name_in(&cd));
            !is_dir
                && (norm == target
                    || (!clean.is_ascii() && String::from_utf8_lossy(&norm) == clean))
        })
        .ok_or(MemberError::NotFound)?;
    let stat = MemberStat {
        is_dir: false,
        comp_size: found.comp_size,
        uncomp_size: found.uncomp_size,
        modified_dos: found.modified,
    };
    if found.encrypted() {
        return Err(MemberError::Encrypted);
    }
    if found.uncomp_size > max_bytes {
        return Err(MemberError::TooLarge {
            size: found.uncomp_size,
            limit: max_bytes,
        });
    }
    let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    // Bound compressed bytes too so a spoofed small `uncomp_size` cannot read GiBs.
    let comp_cap = (max_bytes.saturating_add(1 << 20)).max(64 << 10);
    if found.comp_size > comp_cap {
        return Err(MemberError::TooLarge {
            size: found.comp_size,
            limit: max_bytes,
        });
    }
    let mut raw = Vec::new();
    let mut read_bytes = 0u64;
    if !read_raw(&mut file, len, found, &mut raw, &mut read_bytes) {
        return Err(MemberError::Corrupt);
    }
    let mut out = Vec::new();
    let mut inflate = Decompress::new(false);
    if !inflate_whole(
        &mut inflate,
        found.method,
        &raw,
        found.uncomp_size,
        &mut out,
        cap,
    ) {
        return Err(MemberError::Corrupt);
    }
    Ok((stat, out))
}

/// Resolved outcome of a single-pass [`scoped_member_with_stat`] lookup.
#[derive(Debug)]
pub enum ScopedOutcome {
    Dir(MemberStat),
    File(MemberStat, ScopedMember),
}

/// Inspect and stage a `.zip` member in a single Central Directory read.
pub fn scoped_member_with_stat(
    archive: &Path,
    inner: &str,
    max_bytes: u64,
    runtime_root: Option<&Path>,
) -> Result<ScopedOutcome, MemberError> {
    let clean = clean_inner(inner).ok_or(MemberError::NotFound)?;
    let md = std::fs::symlink_metadata(archive).map_err(|_| MemberError::Io)?;
    if !md.file_type().is_file() {
        return Err(MemberError::Io);
    }
    let mut file = File::open(archive).map_err(|_| MemberError::Io)?;
    let len = md.len();
    let (cd, entries) = read_cd(&mut file, len).ok_or(MemberError::Corrupt)?;
    let Some(ms) = stat_in_cd(&cd, &entries, clean) else {
        return Err(MemberError::NotFound);
    };
    if ms.is_dir {
        return Ok(ScopedOutcome::Dir(ms));
    }
    let target = target_bytes(clean);
    let found = entries
        .iter()
        .find(|e| {
            let (norm, is_dir) = norm_bytes(e.name_in(&cd));
            !is_dir
                && (norm == target
                    || (!clean.is_ascii() && String::from_utf8_lossy(&norm) == clean))
        })
        .ok_or(MemberError::NotFound)?;
    if found.encrypted() {
        return Err(MemberError::Encrypted);
    }
    if found.uncomp_size > max_bytes {
        return Err(MemberError::TooLarge {
            size: found.uncomp_size,
            limit: max_bytes,
        });
    }
    let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let comp_cap = (max_bytes.saturating_add(1 << 20)).max(64 << 10);
    if found.comp_size > comp_cap {
        return Err(MemberError::TooLarge {
            size: found.comp_size,
            limit: max_bytes,
        });
    }
    let mut raw = Vec::new();
    let mut read_bytes = 0u64;
    if !read_raw(&mut file, len, found, &mut raw, &mut read_bytes) {
        return Err(MemberError::Corrupt);
    }
    let mut bytes = Vec::new();
    let mut inflate = Decompress::new(false);
    if !inflate_whole(
        &mut inflate,
        found.method,
        &raw,
        found.uncomp_size,
        &mut bytes,
        cap,
    ) {
        return Err(MemberError::Corrupt);
    }
    let guard = write_ephemeral(clean, &bytes, runtime_root)?;
    Ok(ScopedOutcome::File(ms, guard))
}

/// Stage a `.zip` member into an ephemeral runtime file (`tmpfs` on Linux) that
/// unlinks itself immediately when the returned [`ScopedMember`] is dropped.
pub fn scoped_member(
    archive: &Path,
    inner: &str,
    max_bytes: u64,
    runtime_root: Option<&Path>,
) -> Result<ScopedMember, MemberError> {
    let clean = clean_inner(inner).ok_or(MemberError::NotFound)?;
    let bytes = read_member(archive, clean, max_bytes)?;
    write_ephemeral(clean, &bytes, runtime_root)
}

fn write_ephemeral(
    clean: &str,
    bytes: &[u8],
    runtime_root: Option<&Path>,
) -> Result<ScopedMember, MemberError> {
    let dir = runtime_base(runtime_root).join("ephemeral");
    ensure_private_dir(&dir).map_err(|_| MemberError::Io)?;
    sweep_dead_ephemeral(&dir);
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = match safe_ext(clean) {
        Some(ext) => format!("eph-{pid}-{seq}.{ext}"),
        None => format!("eph-{pid}-{seq}"),
    };
    let path = dir.join(file_name);
    write_private(&path, bytes).map_err(|_| MemberError::Io)?;
    Ok(ScopedMember(path))
}

/// Stage a `.zip` member into a single rolling slot (`slot-{tag}`), deleting any
/// previous file in that slot first so at most one active file ever exists.
pub fn stage_single_member(
    archive: &Path,
    inner: &str,
    max_bytes: u64,
    runtime_root: Option<&Path>,
    tag: &str,
) -> Result<PathBuf, MemberError> {
    let clean = clean_inner(inner).ok_or(MemberError::NotFound)?;
    let bytes = read_member(archive, clean, max_bytes)?;
    let slot_dir = runtime_base(runtime_root).join(format!("slot-{tag}"));
    clear_dir_files(&slot_dir);
    ensure_private_dir(&slot_dir).map_err(|_| MemberError::Io)?;
    let target = slot_dir.join(safe_leaf_name(clean));
    write_private(&target, &bytes).map_err(|_| MemberError::Io)?;
    Ok(target)
}

/// Remove any file held in `slot-{tag}` (or all slots when `tag` is `None`).
pub fn clear_staged_members(runtime_root: Option<&Path>, tag: Option<&str>) {
    let base = runtime_base(runtime_root);
    match tag {
        Some(t) => {
            let slot_dir = base.join(format!("slot-{t}"));
            clear_dir_files(&slot_dir);
            let _ = std::fs::remove_dir(&slot_dir);
        }
        None => {
            let _ = std::fs::remove_dir_all(&base);
        }
    }
}

/// Remove any legacy preview cache directories left by older runs.
pub fn purge_legacy_member_dirs(extra: &[&Path]) {
    for dir in extra {
        let _ = std::fs::remove_dir_all(dir);
    }
    if let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("scour-member") {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

fn clean_inner(inner: &str) -> Option<&str> {
    if inner.contains(['\\', '\0']) {
        return None;
    }
    let clean = inner.trim_matches('/');
    (!clean.is_empty()
        && !clean
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == ".."))
    .then_some(clean)
}

fn safe_ext(clean: &str) -> Option<&str> {
    clean
        .rsplit('/')
        .next()
        .and_then(|leaf| leaf.rsplit_once('.'))
        .map(|(_, e)| e)
        .filter(|e| !e.is_empty() && e.len() <= 12 && e.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn safe_leaf_name(clean: &str) -> String {
    let leaf = clean.rsplit('/').next().unwrap_or("member");
    let sanitized: String = leaf
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        "member".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn runtime_base(runtime_root: Option<&Path>) -> PathBuf {
    if let Some(root) = runtime_root {
        return root.to_path_buf();
    }
    #[cfg(unix)]
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("scour").join("zip-preview");
    }
    #[cfg(unix)]
    {
        let uid = unsafe { libc::geteuid() };
        std::env::temp_dir().join(format!("scour-zip-preview-{uid}"))
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join("scour-zip-preview")
    }
}

fn sweep_dead_ephemeral(dir: &Path) {
    static SWEPT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    SWEPT.get_or_init(|| {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let me = std::process::id();
        for e in rd.flatten() {
            let name = e.file_name();
            let s = name.to_string_lossy();
            let Some(rest) = s.strip_prefix("eph-") else {
                continue;
            };
            let Some((pid_str, _)) = rest.split_once('-') else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == me {
                continue;
            }
            #[cfg(unix)]
            let alive = unsafe { libc::kill(pid as i32, 0) == 0 };
            #[cfg(not(unix))]
            let alive = false;
            if !alive {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

fn clear_dir_files(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let _ = std::fs::remove_file(e.path());
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = open_private(path)?;
    if let Err(e) = f.write_all(bytes) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

fn read_cd(file: &mut File, len: u64) -> Option<(Vec<u8>, Vec<Entry>)> {
    let mut cd = Vec::new();
    let mut entries = Vec::new();
    let mut read_bytes = 0u64;
    load_central(file, len, &mut cd, &mut read_bytes, |e| entries.push(e)).then_some((cd, entries))
}

fn norm_bytes(raw: &[u8]) -> (Vec<u8>, bool) {
    let is_dir = raw.last().is_some_and(|&b| b == b'/' || b == b'\\');
    let mut start = 0usize;
    while start < raw.len() && (raw[start] == b'/' || raw[start] == b'\\') {
        start += 1;
    }
    let mut end = raw.len();
    while end > start && (raw[end - 1] == b'/' || raw[end - 1] == b'\\') {
        end -= 1;
    }
    let out = raw[start..end]
        .iter()
        .map(|&b| if b == b'\\' { b'/' } else { b })
        .collect();
    (out, is_dir)
}

fn target_bytes(clean: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(clean.len());
    for c in clean.chars() {
        let u = c as u32;
        if (0xF780..=0xF7FF).contains(&u) {
            out.push((u - 0xF700) as u8);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}

/// The folder, made if it is not there, and refused if it is not this account's
/// own: the name under `/tmp` is one anybody could have taken first, and what is
/// written there is somebody's file out of an archive.
fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let md = std::fs::symlink_metadata(dir)?;
        // SAFETY: takes nothing and cannot fail.
        if !md.is_dir() || md.uid() != unsafe { libc::geteuid() } {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // Made here, never written through: a link or a file left at the name goes.
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<File> {
    File::create(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A folder anybody could have made first is used only as this account's own,
    /// and nothing is written through a link left inside it.
    #[test]
    fn a_member_is_written_nowhere_but_into_its_own_folder() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let (dir, theirs) = (tmp.path().join("preview"), tmp.path().join("theirs"));
        std::fs::create_dir(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("mode");
        ensure_private_dir(&dir).expect("ours");
        let mode = std::fs::metadata(&dir).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);

        std::fs::write(&theirs, b"kept").expect("write");
        let member = dir.join("member");
        std::os::unix::fs::symlink(&theirs, &member).expect("link");
        write_private(&member, b"new").expect("write");
        assert_eq!(std::fs::read(&theirs).expect("read"), b"kept");
        assert_eq!(std::fs::read(&member).expect("read"), b"new");

        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&dir, &link).expect("link");
        assert!(
            ensure_private_dir(&link).is_err(),
            "a link is somebody's choice"
        );
        assert!(ensure_private_dir(Path::new("/usr")).is_err(), "another's");
    }
}
