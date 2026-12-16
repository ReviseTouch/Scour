//! The Mac's own trash, asked for real: each test takes back what it put there.

use std::path::{Path, PathBuf};

use super::*;

/// A folder of the test's own under the temporary one, gone when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("scour-trash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        Scratch(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_goes_to_the_trash_finder_shows_and_can_be_put_back() {
    let dir = Scratch::new("file");
    let file = dir.path().join("çay listesi.txt");
    std::fs::write(&file, b"x").expect("write");
    assert!(can_trash(&file));
    let landed = trash(&file).expect("trashed");
    let _gone = Landed(landed.clone());
    assert!(!file.exists(), "it left where it was");
    assert!(landed.exists(), "{} is not there", landed.display());
    // `~/.Trash`, or a volume's `.Trashes/<uid>`: never the freedesktop one.
    let into = landed.to_string_lossy();
    assert!(
        into.contains("/.Trash/") || into.contains("/.Trashes/"),
        "{into}"
    );
}

#[test]
fn a_folder_goes_whole() {
    let dir = Scratch::new("folder");
    let folder = dir.path().join("klasör");
    std::fs::create_dir(&folder).expect("mkdir");
    std::fs::write(folder.join("a"), b"a").expect("write");
    let landed = trash(&folder).expect("trashed");
    let _gone = Landed(landed.clone());
    assert!(!folder.exists());
    assert!(landed.join("a").is_file());
}

#[test]
fn what_is_not_there_or_has_no_name_is_said_so() {
    let dir = Scratch::new("none");
    let none = dir.path().join("yok");
    assert!(!can_trash(&none));
    assert!(matches!(trash(&none), Err(Error::Missing(_))));
    assert!(!can_trash(Path::new("/")));
    assert!(matches!(trash(Path::new("/")), Err(Error::Unnamed(_))));
}

/// Whatever a test put in the trash, taken out again.
struct Landed(PathBuf);

impl Drop for Landed {
    fn drop(&mut self) {
        let _ = erase(&self.0);
    }
}
