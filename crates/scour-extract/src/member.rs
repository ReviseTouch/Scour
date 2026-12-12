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
    let mut file = File::open(archive).ok()?;
    let len = file.metadata().ok()?.len();
    let (cd, entries) = read_cd(&mut file, len)?;
    let clean = inner.trim_matches('/');
    if clean.is_empty() {
        return None;
    }
    let dir_prefix = format!("{clean}/");
    let mut saw_child = false;
    for e in &entries {
        let name = norm_name(e.name_in(&cd));
        let is_dir = name.ends_with('/');
        let trimmed = name.trim_matches('/');
        if trimmed == clean {
            return Some(MemberStat {
                is_dir,
                comp_size: if is_dir { 0 } else { e.comp_size },
                uncomp_size: if is_dir { 0 } else { e.uncomp_size },
                modified_dos: e.modified,
            });
        }
        if trimmed.starts_with(&dir_prefix) {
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
    let clean = clean_inner(inner).ok_or(MemberError::NotFound)?;
    let mut file = File::open(archive).map_err(|_| MemberError::Io)?;
    let len = file.metadata().map_err(|_| MemberError::Io)?.len();
    let (cd, entries) = read_cd(&mut file, len).ok_or(MemberError::Corrupt)?;
    let found = entries
        .iter()
        .find(|e| {
            let name = norm_name(e.name_in(&cd));
            !name.ends_with('/') && name.trim_matches('/') == clean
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
    Ok(out)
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
    let dir = runtime_base(runtime_root).join("ephemeral");
    ensure_private_dir(&dir).map_err(|_| MemberError::Io)?;
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = match safe_ext(clean) {
        Some(ext) => format!("eph-{pid}-{seq}.{ext}"),
        None => format!("eph-{pid}-{seq}"),
    };
    let path = dir.join(file_name);
    write_private(&path, &bytes).map_err(|_| MemberError::Io)?;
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
    let clean = inner.trim_matches('/');
    (!clean.is_empty() && !clean.split('/').any(|s| s == "..")).then_some(clean)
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
    std::env::temp_dir().join("scour-zip-preview")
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
    load_central(file, len, &mut cd, &mut read_bytes, |e| entries.push(e))
        .then_some((cd, entries))
}

fn norm_name(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).replace('\\', "/")
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<File> {
    File::create(path)
}
