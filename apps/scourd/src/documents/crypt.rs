//! Whether a document's text may be written where the cache is: never from
//! an encrypted volume to one that is not. Where that cannot be known, only
//! a document on the cache's own volume is kept.

use std::path::Path;

pub(crate) fn may_keep(document: &Path, cache: &Path) -> bool {
    let real;
    let document = match document
        .to_str()
        .and_then(scour_core::path::split_archive_member)
    {
        Some((archive, _)) => {
            real = scour_core::path::to_path(archive);
            real.as_path()
        }
        None => document,
    };
    decide(encrypted(document), encrypted(cache), || {
        same_volume(document, cache)
    })
}

/// The rule, apart from how each volume is asked about: a plain document
/// anywhere; an encrypted one only into an encrypted cache; not knowing,
/// only onto the cache's own volume.
fn decide(document: Option<bool>, cache: Option<bool>, same: impl FnOnce() -> bool) -> bool {
    match (document, cache) {
        (Some(false), _) | (Some(true), Some(true)) => true,
        _ => same(),
    }
}

#[cfg(unix)]
fn same_volume(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

/// The drive or share each is on, by its prefix: `C:`, `\\server\share`.
#[cfg(not(unix))]
fn same_volume(a: &Path, b: &Path) -> bool {
    let prefix = |p: &Path| {
        p.components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
    };
    prefix(a).is_some() && prefix(a) == prefix(b)
}

/// Linux: the block device under the mount holding `path` is, or stands on,
/// a dm-crypt mapping (LUKS, plain dm-crypt, LVM on LUKS).
#[cfg(target_os = "linux")]
fn encrypted(path: &Path) -> Option<bool> {
    let path = std::fs::canonicalize(path).ok()?;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let source = mounts
        .lines()
        .filter_map(mount_and_source)
        .filter(|(at, _)| path.starts_with(at))
        .max_by_key(|(at, _)| at.len())
        .map(|(_, source)| source)?;
    if !source.starts_with("/dev/") {
        // A network, memory or FUSE filesystem: not ours to judge.
        return None;
    }
    let device = std::fs::canonicalize(&source).ok()?;
    let name = device.file_name()?.to_str()?.to_owned();
    Some(stands_on_crypt(&name, 0))
}

#[cfg(target_os = "linux")]
fn mount_and_source(line: &str) -> Option<(String, String)> {
    let fields: Vec<&str> = line.split(' ').collect();
    let at = unescape(fields.get(4)?);
    let dash = fields.iter().position(|f| *f == "-")?;
    Some((at, unescape(fields.get(dash + 2)?)))
}

#[cfg(target_os = "linux")]
fn unescape(field: &str) -> String {
    field
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\134", "\\")
}

/// A dm device whose uuid says `CRYPT-`, or one built on such a device.
#[cfg(target_os = "linux")]
fn stands_on_crypt(device: &str, depth: u8) -> bool {
    if depth > 8 {
        return false;
    }
    let base = Path::new("/sys/class/block").join(device);
    let uuid = std::fs::read_to_string(base.join("dm/uuid")).unwrap_or_default();
    if uuid.starts_with("CRYPT-") {
        return true;
    }
    std::fs::read_dir(base.join("slaves"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|s| stands_on_crypt(&s.file_name().to_string_lossy(), depth + 1))
}

/// Android: shared storage (`/storage/emulated`) is `/data/media` behind
/// FUSE, on the one partition the app's own folder is on, encrypted with it
/// — file-based encryption is required of every phone since Android 10. A
/// card or a stick is not known.
#[cfg(target_os = "android")]
fn encrypted(path: &Path) -> Option<bool> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    on_phone_storage(&path).then_some(true)
}

#[cfg(any(target_os = "android", test))]
fn on_phone_storage(path: &Path) -> bool {
    path.starts_with("/data") || path.starts_with("/storage/emulated")
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn encrypted(_path: &Path) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_encrypted_documents_text_never_reaches_a_plain_volume() {
        let (yes, no) = (Some(true), Some(false));
        // Encrypted document, plain cache elsewhere: never, whatever the volume says.
        assert!(!decide(yes, no, || false));
        assert!(decide(yes, yes, || false));
        assert!(decide(no, no, || false));
        assert!(decide(no, None, || false));
        // Not known: only on the cache's own volume.
        assert!(!decide(None, no, || false));
        assert!(decide(None, no, || true));
        assert!(!decide(yes, None, || false));
        assert!(decide(yes, None, || true));
    }

    #[test]
    fn a_phones_own_storage_is_known_and_a_card_is_not() {
        assert!(on_phone_storage(Path::new(
            "/storage/emulated/0/Download/a.pdf"
        )));
        assert!(on_phone_storage(Path::new(
            "/data/user/0/app/files/state/texts"
        )));
        assert!(!on_phone_storage(Path::new("/storage/1A2B-3C4D/a.pdf")));
        assert!(!on_phone_storage(Path::new("/storage/emulatedx/a.pdf")));
    }

    #[test]
    fn a_document_on_the_caches_own_volume_is_always_kept() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().join("a.pdf");
        std::fs::write(&doc, b"x").unwrap();
        assert!(may_keep(&doc, dir.path()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mountinfo_lines_are_read() {
        let line =
            "36 35 98:0 /mnt1 /mnt/my\\040disk rw,noatime master:1 - ext3 /dev/mapper/luks-1 rw";
        assert_eq!(
            mount_and_source(line),
            Some(("/mnt/my disk".into(), "/dev/mapper/luks-1".into()))
        );
        // No device called this; nothing to stand on.
        assert!(!stands_on_crypt("no-such-device", 0));
    }
}
