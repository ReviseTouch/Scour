//! What a file may be called, and giving it a different name. One copy of the
//! checks for every face, each returning why rather than a bool.
//!
//! It does not move files: a new name with a slash is refused rather than
//! followed, because a box beside a file name that relocates the file is a trap.

use std::path::{Path, PathBuf};

/// Why a name was refused. Each is an English sentence a face can show as it is,
/// and therefore a catalogue key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Nothing was typed.
    Empty,
    /// `/` — that is a move, and this is not a move.
    HasSlash,
    /// `.` or `..`, which name a directory rather than a file in one.
    Dots,
    /// A NUL byte, which no filesystem will take.
    HasNul,
    /// Ends in a space or a dot: legal here, invisible, refused by Windows.
    TrailingSpace,
    /// Longer than a filesystem component may be.
    TooLong,
    /// Something is already called that, in that folder.
    Taken,
    /// The same name it already has.
    Unchanged,
    /// The filesystem said no, for a reason other than the name being taken.
    Failed,
}

impl Refusal {
    /// The English sentence, and therefore the catalogue key.
    pub fn msgid(self) -> &'static str {
        match self {
            Refusal::Empty => "a name cannot be empty",
            Refusal::HasSlash => "a name cannot contain a slash",
            Refusal::Dots => "that names a folder, not a file in one",
            Refusal::HasNul => "that is not a name a filesystem will take",
            Refusal::TrailingSpace => "a name should not end in a space or a dot",
            Refusal::TooLong => "that name is too long",
            Refusal::Taken => "something is already called that",
            Refusal::Unchanged => "that is the name it already has",
            Refusal::Failed => "the file could not be renamed",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.msgid())
    }
}

/// The longest a single path component may be: `NAME_MAX` is 255 bytes, not
/// characters, so a 200-letter non-ASCII name is over it.
const NAME_MAX: usize = 255;

/// Would this be a legal new name for that path? Answers before anything is
/// touched, so a face can grey a button while somebody is still typing.
pub fn check(path: &Path, new_name: &str) -> Result<(), Refusal> {
    if new_name.is_empty() {
        return Err(Refusal::Empty);
    }
    if new_name.contains('/') {
        return Err(Refusal::HasSlash);
    }
    if new_name.contains('\0') {
        return Err(Refusal::HasNul);
    }
    // Windows reads these in a name as something else: a backslash is a move
    // to another folder, a colon a stream of another file or a drive, and the
    // device names open the device.
    if cfg!(windows) {
        if new_name.contains('\\') {
            return Err(Refusal::HasSlash);
        }
        let stem = new_name.split('.').next().unwrap_or_default();
        let device = matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON" | "PRN" | "AUX" | "NUL"
        ) || (stem.len() == 4
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
        if device
            || new_name
                .chars()
                .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err(Refusal::HasNul);
        }
    }
    if new_name == "." || new_name == ".." {
        return Err(Refusal::Dots);
    }
    if new_name.ends_with(' ') || new_name.ends_with('.') {
        return Err(Refusal::TrailingSpace);
    }
    if new_name.len() > NAME_MAX {
        return Err(Refusal::TooLong);
    }
    if path.file_name().and_then(|n| n.to_str()) == Some(new_name) {
        return Err(Refusal::Unchanged);
    }
    if beside(path, new_name).symlink_exists() {
        return Err(Refusal::Taken);
    }
    Ok(())
}

/// Give it the new name and say where it now is. The checks run again here:
/// between typing and pressing, something else can take the name that was free.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, Refusal> {
    check(path, new_name)?;
    let to = beside(path, new_name);
    // `rename`, not `copy` + `remove`: atomic, keeps the inode, and a failure
    // leaves the original where it was.
    match std::fs::rename(path, &to) {
        Ok(()) => Ok(to),
        // Somebody won the race between the check above and this line.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Refusal::Taken),
        // Not "taken": a name that is free was being reported as used.
        Err(_) => Err(Refusal::Failed),
    }
}

/// The same folder, a different name.
fn beside(path: &Path, name: &str) -> PathBuf {
    match path.parent() {
        Some(dir) => dir.join(name),
        None => PathBuf::from(name),
    }
}

trait SymlinkExists {
    /// Is there anything there, including a symlink pointing nowhere?
    /// `Path::exists` follows links, so a broken link would read as free.
    fn symlink_exists(&self) -> bool;
}

impl SymlinkExists for PathBuf {
    fn symlink_exists(&self) -> bool {
        std::fs::symlink_metadata(self).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own per call: a Mac's clock moves by the microsecond, and
    /// two tests side by side took one name from it.
    fn sandbox() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let at = std::env::temp_dir().join(format!(
            "scour-name-test-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    #[test]
    fn every_refusal_says_which_one_it_is() {
        let box_ = sandbox();
        let file = box_.join("notes.txt");
        std::fs::write(&file, b"x").unwrap();

        assert_eq!(check(&file, ""), Err(Refusal::Empty));
        assert_eq!(check(&file, "a/b"), Err(Refusal::HasSlash));
        assert_eq!(check(&file, ".."), Err(Refusal::Dots));
        assert_eq!(check(&file, "a\0b"), Err(Refusal::HasNul));
        assert_eq!(check(&file, "notes "), Err(Refusal::TrailingSpace));
        assert_eq!(check(&file, "notes."), Err(Refusal::TrailingSpace));
        assert_eq!(check(&file, "notes.txt"), Err(Refusal::Unchanged));
        assert_eq!(check(&file, &"x".repeat(256)), Err(Refusal::TooLong));
        assert_eq!(check(&file, "başka.txt"), Ok(()));

        std::fs::remove_dir_all(&box_).ok();
    }

    #[test]
    fn the_length_is_counted_in_bytes_because_that_is_what_the_kernel_counts() {
        let box_ = sandbox();
        let file = box_.join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        // 200 characters, 400 bytes.
        let long = "ğ".repeat(200);
        assert_eq!(long.chars().count(), 200);
        assert_eq!(check(&file, &long), Err(Refusal::TooLong));
        std::fs::remove_dir_all(&box_).ok();
    }

    #[test]
    fn a_name_already_in_use_is_refused_before_anything_moves() {
        let box_ = sandbox();
        let a = box_.join("a.txt");
        let b = box_.join("b.txt");
        std::fs::write(&a, b"one").unwrap();
        std::fs::write(&b, b"two").unwrap();

        assert_eq!(check(&a, "b.txt"), Err(Refusal::Taken));
        assert_eq!(rename(&a, "b.txt"), Err(Refusal::Taken));
        // Nothing happened to either of them.
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        assert_eq!(std::fs::read(&b).unwrap(), b"two");

        std::fs::remove_dir_all(&box_).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_pointing_nowhere_still_holds_its_name() {
        let box_ = sandbox();
        let file = box_.join("real.txt");
        std::fs::write(&file, b"x").unwrap();
        let dangling = box_.join("gone.txt");
        std::os::unix::fs::symlink(box_.join("never-existed"), &dangling).unwrap();
        assert!(
            !dangling.exists(),
            "the test's premise: it follows the link"
        );

        assert_eq!(check(&file, "gone.txt"), Err(Refusal::Taken));

        std::fs::remove_dir_all(&box_).ok();
    }

    #[test]
    fn a_rename_keeps_the_bytes_and_moves_nothing_else() {
        let box_ = sandbox();
        let file = box_.join("before.txt");
        std::fs::write(&file, b"hello").unwrap();

        let now = rename(&file, "after.txt").expect("renamed");
        assert_eq!(now, box_.join("after.txt"));
        assert!(!file.exists());
        assert_eq!(std::fs::read(&now).unwrap(), b"hello");

        std::fs::remove_dir_all(&box_).ok();
    }
}
