//! Put something on the desktop's clipboard through the desktop's own helper
//! program, so no face has to know whether it is under Wayland or X11. Copying a
//! file is not copying its path: a file manager pastes a file only from a list
//! of files, and which of the two kinds of list it reads is its desktop's.
//! On Wayland `wl-copy` holds the selection while alive, so it is not waited on.
//! A Mac and Windows are asked directly (see `mac`, `windows`): `pbcopy` takes
//! text alone and reads it in whatever encoding the locale says, and Windows
//! ships no helper that takes files.

#[cfg(not(any(target_os = "macos", windows)))]
use std::io::Write;
use std::path::Path;
#[cfg(not(any(target_os = "macos", windows)))]
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

#[derive(Debug)]
pub enum Error {
    /// No clipboard helper on this machine.
    NoHelper,
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoHelper => write!(
                f,
                "no clipboard helper found — install wl-clipboard, xclip or xsel"
            ),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(not(any(target_os = "macos", windows)))]
/// One way of talking to the clipboard, and how to ask it for a MIME type.
struct Helper {
    program: &'static str,
    /// Arguments for plain text.
    plain: &'static [&'static str],
    /// Arguments for a named MIME type, with `{}` standing for it.
    typed: &'static [&'static str],
}

/// In the order they are tried: Wayland first, since `wl-copy` under X11 fails
/// immediately; `xclip` before `xsel`, since only it can be told a MIME type.
#[cfg(not(any(target_os = "macos", windows)))]
const HELPERS: &[Helper] = &[
    Helper {
        program: "wl-copy",
        plain: &["--type", "text/plain;charset=utf-8"],
        typed: &["--type", "{}"],
    },
    Helper {
        program: "xclip",
        plain: &["-selection", "clipboard", "-i"],
        typed: &["-selection", "clipboard", "-t", "{}", "-i"],
    },
    Helper {
        program: "xsel",
        plain: &["--clipboard", "--input"],
        // `xsel` cannot name a type, so [`files`] returns `NoHelper` rather
        // than pasting a path.
        typed: &[],
    },
];

/// Is there anything on this machine that can do it? For a menu that would rather
/// leave an item out than fail after the press.
pub fn available() -> bool {
    #[cfg(any(target_os = "macos", windows))]
    return true;
    #[cfg(not(any(target_os = "macos", windows)))]
    HELPERS.iter().any(|h| found(h.program))
}

/// Put text on the clipboard.
pub fn text(s: &str) -> Result<(), Error> {
    #[cfg(target_os = "macos")]
    return mac::text(s);
    #[cfg(windows)]
    return windows::text(s);
    #[cfg(not(any(target_os = "macos", windows)))]
    for h in HELPERS {
        if !found(h.program) {
            continue;
        }
        return feed(h.program, h.plain, &[], s.as_bytes());
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    Err(Error::NoHelper)
}

/// Put files on the clipboard, so that a file manager pastes the files. Not the
/// same as putting their paths on it as text.
pub fn files(paths: &[&Path]) -> Result<(), Error> {
    #[cfg(target_os = "macos")]
    return mac::files(paths);
    #[cfg(windows)]
    return windows::files(paths);
    #[cfg(not(any(target_os = "macos", windows)))]
    files_by_helper(paths)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn files_by_helper(paths: &[&Path]) -> Result<(), Error> {
    let uris: Vec<String> = paths.iter().map(|p| uri(p)).collect();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let (kind, list) = listed(&uris, &desktop);
    for h in HELPERS {
        if found(h.program) && !h.typed.is_empty() {
            return feed(h.program, h.typed, &[kind], list.as_bytes());
        }
    }
    Err(Error::NoHelper)
}

/// The list this desktop's file manager reads, and its type. One of the two,
/// because a helper offers one type and takes the clipboard from the one
/// before it. KDE reads the standard list alone; GNOME, Cinnamon, MATE and
/// Xfce look for GNOME's.
#[cfg(any(test, not(any(target_os = "macos", windows))))]
fn listed(uris: &[String], desktop: &str) -> (&'static str, String) {
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("kde")) {
        ("text/uri-list", uris.join("\r\n"))
    } else {
        (
            "x-special/gnome-copied-files",
            format!("copy\n{}", uris.join("\n")),
        )
    }
}

/// Files as Windows passes them between programs: a `DROPFILES` header of ten
/// words, saying how long it is and that the names are UTF-16, then each name
/// ended by a zero and the list by another.
#[cfg(any(test, windows))]
fn dropped(names: &[Vec<u16>]) -> Vec<u16> {
    let mut block = vec![20, 0, 0, 0, 0, 0, 0, 0, 1, 0];
    for name in names {
        block.extend_from_slice(name);
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(not(any(target_os = "macos", windows)))]
fn feed(program: &str, args: &[&str], subst: &[&str], body: &[u8]) -> Result<(), Error> {
    let mut command = Command::new(program);
    let mut fill = subst.iter();
    for a in args {
        match (*a == "{}", fill.next()) {
            (true, Some(v)) => command.arg(v),
            _ => command.arg(a),
        };
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(Error::Io)?;
    child
        .stdin
        .take()
        .ok_or(Error::NoHelper)?
        .write_all(body)
        .map_err(Error::Io)?;
    // Not waited for: `wl-copy` stays alive holding the selection, so waiting
    // would hang the caller for as long as the copy is useful.
    Ok(())
}

#[cfg(any(test, not(any(target_os = "macos", windows))))]
/// `file:///home/a%20b/notes.txt` — the form a file manager expects. RFC 3986
/// percent-encoding, with `/` left literal so a stray paste is still readable.
fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(not(any(target_os = "macos", windows)))]
/// Is this program on `PATH`? Read directly rather than through `which`: spawning
/// a process to learn whether a process exists is the cost being avoided.
fn found(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let at = dir.join(program);
                std::fs::metadata(&at).map(|m| m.is_file()).unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_is_escaped_where_it_has_to_be_and_readable_where_it_does_not() {
        assert_eq!(
            uri(Path::new("/home/a/notes.txt")),
            "file:///home/a/notes.txt"
        );
        assert_eq!(
            uri(Path::new("/home/a b/x.txt")),
            "file:///home/a%20b/x.txt"
        );
        // Non-ASCII names are the ordinary case here, not an edge one.
        assert_eq!(uri(Path::new("/ev/çay.md")), "file:///ev/%C3%A7ay.md");
        // A percent that was already in the name must not read as an escape.
        assert_eq!(uri(Path::new("/a/50%.txt")), "file:///a/50%25.txt");
    }

    #[test]
    fn a_desktop_is_given_the_list_its_file_manager_reads() {
        let uris = ["file:///a".to_owned(), "file:///b".to_owned()];
        let (kind, list) = listed(&uris, "KDE");
        assert_eq!(
            (kind, list.as_str()),
            ("text/uri-list", "file:///a\r\nfile:///b")
        );
        for other in ["GNOME", "ubuntu:GNOME", "X-Cinnamon", "XFCE", ""] {
            let (kind, list) = listed(&uris, other);
            assert_eq!(kind, "x-special/gnome-copied-files", "{other}");
            assert_eq!(list, "copy\nfile:///a\nfile:///b");
        }
    }

    #[test]
    fn a_windows_list_is_a_header_and_names_ended_twice() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let block = dropped(&[wide("C:\\a"), wide("D:\\ş")]);
        // `pFiles`, the point, `fNC`, `fWide`: five 32-bit fields.
        assert_eq!(block[..10], [20, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(String::from_utf16_lossy(&block[10..]), "C:\\a\0D:\\ş\0\0");
    }

    /// A `typed` list that lost its `{}` would send those two characters as the
    /// MIME type.
    #[test]
    #[cfg(not(any(target_os = "macos", windows)))]
    fn a_helper_that_can_name_a_type_has_somewhere_to_put_it() {
        for h in HELPERS {
            assert!(!h.plain.is_empty(), "{} has no plain arguments", h.program);
            if !h.typed.is_empty() {
                assert!(
                    h.typed.contains(&"{}"),
                    "{} claims a type it has no slot for",
                    h.program
                );
            }
        }
        assert!(
            HELPERS.iter().any(|h| !h.typed.is_empty()),
            "nothing here can copy a file"
        );
    }

    #[test]
    #[cfg(not(any(target_os = "macos", windows)))]
    fn a_program_that_is_not_installed_is_not_found() {
        assert!(!found("scour-a-program-nobody-has"));
        // Something every machine running these tests has.
        assert!(found("sh"));
    }
}
