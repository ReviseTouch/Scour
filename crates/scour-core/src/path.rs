//! One separator, everywhere — and every name representable.
//!
//! Paths cross this boundary as `/`-separated strings on every platform. A Unix
//! name need not be UTF-8, so an invalid byte `0xNN` is *encoded* into `U+F7NN`
//! rather than replaced: `same-\xfe` and `same-\xff` have to stay two rows.

use std::path::{Path, PathBuf};

/// The private-use block invalid bytes are encoded into. `0xNN` → `BASE + NN`.
/// A name legitimately holding `U+F700..=U+F7FF` collides; nothing assigns them.
const BASE: u32 = 0xF700;

/// The virtual boundary between a `.zip` file on disk and a member inside it.
pub const ARCHIVE_SEP: &str = "!/";

/// Whether `ext` (lowercase ASCII) names a ZIP-directory container whose members
/// can be previewed virtually via `container.ext!/inner/path`.
pub fn is_zip_container_ext(ext: &str) -> bool {
    matches!(
        ext,
        "zip"
            | "apk"
            | "aab"
            | "aar"
            | "jar"
            | "war"
            | "ear"
            | "whl"
            | "vsix"
            | "nupkg"
            | "crx"
            | "xpi"
            | "ipa"
            | "cbz"
            | "kmz"
            | "odt"
            | "ods"
            | "odp"
            | "docx"
            | "xlsx"
            | "pptx"
            | "epub"
    )
}

/// Whether `archive_path` supports direct virtual member preview (`archive!/member`).
pub fn can_preview_archive_members(archive_path: &str) -> bool {
    let leaf = archive_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(archive_path);
    is_zip_container_ext(&crate::ext_of(leaf))
}

/// Split a virtual archive member path (`"/a/2024.zip!/dir/doc.pdf"`) into
/// `("/a/2024.zip", "dir/doc.pdf")`. Rejects empty or traversal (`..`) members
/// and ordinary folders whose name happens to end with `!`.
pub fn split_archive_member(path: &str) -> Option<(&str, &str)> {
    let mut from = 0;
    while let Some(rel) = path[from..].find(ARCHIVE_SEP) {
        let at = from + rel;
        let archive = &path[..at];
        if can_preview_archive_members(archive) {
            let inner = &path[at + ARCHIVE_SEP.len()..];
            if inner.is_empty()
                || inner.contains(['\\', '\0'])
                || inner
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
            {
                return None;
            }
            return Some((archive, inner));
        }
        from = at + ARCHIVE_SEP.len();
    }
    None
}

/// Join a `.zip` path on disk with a normalized `/`-separated inner path.
pub fn join_archive_member(archive: &str, inner: &str) -> String {
    let clean = inner.trim_matches('/');
    format!("{archive}{ARCHIVE_SEP}{clean}")
}

/// `(zip_name, inner_dir)` for a virtual archive member; `inner_dir` is empty at the root.
pub fn archive_location_parts(path: &str) -> Option<(&str, &str)> {
    let (archive, inner) = split_archive_member(path)?;
    let zip_name = archive.rsplit('/').next().unwrap_or(archive);
    let inner_dir = match inner.rfind('/') {
        Some(i) if i > 0 => &inner[..i],
        _ => "",
    };
    Some((zip_name, inner_dir))
}

/// Display folder breadcrumb for a virtual archive member (`"2024.zip › faturalar"`).
pub fn archive_location_display(path: &str) -> Option<String> {
    let (zip_name, inner_dir) = archive_location_parts(path)?;
    if inner_dir.is_empty() {
        Some(zip_name.to_owned())
    } else {
        Some(format!("{zip_name} › {inner_dir}"))
    }
}

/// A platform path as the rest of Scour sees it.
pub fn normalise(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_owned()
    }
}

pub fn from_path(p: &Path) -> String {
    from_bytes(&bytes_of(p))
}

/// A full path rather than a name: from the root, a drive's letter or a share.
/// Forward slashes, as [`normalise`] leaves them.
pub fn is_full(p: &str) -> bool {
    p.starts_with('/') || (cfg!(windows) && drive_of(p).is_some())
}

/// A folder without the slash at its end, except where that slash is the
/// folder: `/`, and `C:/`, since `C:` alone is wherever that drive last was.
pub fn folder_named(p: &str) -> String {
    let bare = p.trim_end_matches('/');
    if bare.is_empty() && !p.is_empty() {
        return "/".to_owned();
    }
    match drive_of(bare) {
        Some("") => format!("{bare}/"),
        _ => bare.to_owned(),
    }
}

/// What follows a drive's letter and colon.
fn drive_of(p: &str) -> Option<&str> {
    let (letter, rest) = p.split_at_checked(2)?;
    let letter = letter.as_bytes();
    (letter[0].is_ascii_alphabetic()
        && letter[1] == b':'
        && (rest.is_empty() || rest.starts_with('/')))
    .then_some(rest)
}

/// The same, for a name that is already bytes — a directory entry, say.
pub fn from_bytes(raw: &[u8]) -> String {
    // The common case is a valid name, and it costs one validation.
    match std::str::from_utf8(raw) {
        Ok(s) => normalise(s),
        Err(_) => normalise(&escape(raw)),
    }
}

/// As this system's own programs write it, for a path that leaves Scour as
/// text: `C:\Users` on Windows, and unchanged elsewhere.
pub fn native(p: &str) -> String {
    if cfg!(windows) {
        p.replace('/', "\\")
    } else {
        p.to_owned()
    }
}

/// Back to something the operating system will accept.
pub fn to_path(p: &str) -> PathBuf {
    let p = native(p);
    if !p.chars().any(is_escaped) {
        return PathBuf::from(p);
    }
    from_os_bytes(&unescape(&p))
}

fn is_escaped(c: char) -> bool {
    (BASE..BASE + 256).contains(&(c as u32))
}

/// Decode as much as is valid, and encode the bytes that are not.
fn escape(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                // SAFETY-free: `valid_up_to` is a UTF-8 boundary by definition.
                out.push_str(std::str::from_utf8(&rest[..good]).unwrap_or_default());
                let bad = e.error_len().unwrap_or(rest.len() - good);
                for &b in &rest[good..good + bad] {
                    out.push(char::from_u32(BASE + u32::from(b)).unwrap_or('\u{fffd}'));
                }
                rest = &rest[good + bad..];
            }
        }
    }
}

fn unescape(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        if is_escaped(c) {
            out.push((c as u32 - BASE) as u8);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}

/// The name as the operating system holds it.
/// A `Cow` so both platforms share one signature: unix borrows, Windows allocates.
#[cfg(unix)]
fn bytes_of(p: &Path) -> std::borrow::Cow<'_, [u8]> {
    use std::os::unix::ffi::OsStrExt;
    std::borrow::Cow::Borrowed(p.as_os_str().as_bytes())
}

#[cfg(unix)]
fn from_os_bytes(raw: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(raw))
}

/// Windows names are ill-formed UTF-16 rather than UTF-8, and the standard library
/// will not hand out their code units; the lossy conversion and its collision stay.
#[cfg(not(unix))]
fn bytes_of(p: &Path) -> std::borrow::Cow<'_, [u8]> {
    std::borrow::Cow::Owned(p.to_string_lossy().into_owned().into_bytes())
}

#[cfg(not(unix))]
fn from_os_bytes(raw: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(raw).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for p in ["/home/u/x.txt", "/a", "relative/thing"] {
            assert_eq!(from_path(&to_path(p)), p);
        }
    }

    #[test]
    #[cfg(unix)]
    fn two_names_that_are_not_utf8_stay_two_names() {
        use std::os::unix::ffi::OsStrExt;
        // `same-\xfe` and `same-\xff` both decoded to `same-\u{fffd}`: one row.
        let a = Path::new(std::ffi::OsStr::from_bytes(b"/t/same-\xfe"));
        let b = Path::new(std::ffi::OsStr::from_bytes(b"/t/same-\xff"));
        assert_ne!(from_path(a), from_path(b), "two files, one name");

        // And each one names its own file again.
        assert_eq!(to_path(&from_path(a)), a);
        assert_eq!(to_path(&from_path(b)), b);

        // A partly valid name keeps its valid part findable by the letters it has.
        let mixed = Path::new(std::ffi::OsStr::from_bytes(b"/t/rapor-\xc3(2).pdf"));
        let s = from_path(mixed);
        assert!(s.contains("rapor-"), "{s:?}");
        assert!(s.ends_with("(2).pdf"), "{s:?}");
        assert_eq!(to_path(&s), mixed);
    }

    #[test]
    #[cfg(unix)]
    fn a_valid_name_is_never_encoded() {
        // The escape must cost nothing and change nothing for ordinary names.
        for p in ["/home/u/Çalışmalar/rapor.pdf", "/home/u/ЖЖ/файл", "/a/漢字"] {
            assert_eq!(from_path(&to_path(p)), p);
            assert!(!p.chars().any(is_escaped));
        }
    }

    #[test]
    fn a_folder_keeps_the_slash_only_where_it_is_the_folder() {
        for (typed, named) in [
            ("/", "/"),
            ("//", "/"),
            ("/home/u/", "/home/u"),
            ("C:/", "C:/"),
            ("C:", "C:/"),
            ("C:/Users/u//", "C:/Users/u"),
            ("//server/share/", "//server/share"),
            ("", ""),
        ] {
            assert_eq!(folder_named(typed), named, "{typed}");
        }
    }

    #[test]
    fn a_full_path_is_told_from_a_name() {
        for full in ["/", "/home/u", "//server/share"] {
            assert!(is_full(full), "{full}");
        }
        for name in ["target", "target/release", ".git/objects", "c", "ç:/x", ""] {
            assert!(!is_full(name), "{name}");
        }
        // A folder may be called `C:` where a drive is not.
        assert_eq!(is_full("C:/Users/u"), cfg!(windows));
        assert_eq!(is_full("d:"), cfg!(windows));
    }

    #[test]
    #[cfg(windows)]
    fn backslashes_do_not_escape_this_crate() {
        assert_eq!(normalise(r"C:\Users\hasan"), "C:/Users/hasan");
        assert_eq!(
            to_path("C:/Users/hasan").to_string_lossy(),
            r"C:\Users\hasan"
        );
    }

    #[test]
    #[cfg(not(windows))]
    fn a_backslash_is_an_ordinary_character_on_unix() {
        // A legal filename character here; rewriting it would rename the file.
        assert_eq!(normalise("/home/u/odd\\name"), "/home/u/odd\\name");
    }

    #[test]
    fn virtual_archive_member_paths_split_safely() {
        let p = join_archive_member("/home/u/2024.ZIP", "faturalar/mart.pdf");
        assert_eq!(p, "/home/u/2024.ZIP!/faturalar/mart.pdf");
        assert_eq!(
            split_archive_member(&p),
            Some(("/home/u/2024.ZIP", "faturalar/mart.pdf"))
        );
        assert_eq!(
            archive_location_display(&p).as_deref(),
            Some("2024.ZIP › faturalar")
        );
        assert_eq!(
            archive_location_display("/home/u/2024.zip!/oku.txt").as_deref(),
            Some("2024.zip")
        );
        assert_eq!(split_archive_member("/home/u/hey!/notes.txt"), None);
        assert_eq!(split_archive_member("/home/u/a.zip!/../etc/passwd"), None);
        assert_eq!(split_archive_member("/home/u/a.zip!/a\\b.txt"), None);
        assert_eq!(split_archive_member("/home/u/a.zip!/a//b.txt"), None);
        assert_eq!(split_archive_member("/home/u/a.zip!/./b.txt"), None);
        assert_eq!(split_archive_member("/home/u/a.zip!/"), None);
        assert_eq!(
            split_archive_member("/home/u/app.apk!/AndroidManifest.xml"),
            Some(("/home/u/app.apk", "AndroidManifest.xml"))
        );
        assert!(!can_preview_archive_members("/home/u/archive.tar.gz"));
    }
}
