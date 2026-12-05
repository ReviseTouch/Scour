//! macOS: the bundles in the folders Finder calls Applications, started with
//! `open`. Never run: there is no Mac here. Names are the bundles' file names;
//! `Info.plist` is often binary and its localised names live elsewhere again.

use super::*;
use std::process::{Command, Stdio};

const FOLDERS: &[&str] = &[
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
];

pub(crate) fn installed() -> Vec<App> {
    let mut out = Vec::new();
    for dir in watched() {
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in listing.flatten() {
            let path = item.path();
            let file = item.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".app") || out.iter().any(|a: &App| a.id == file) {
                continue;
            }
            out.push(App {
                id: path.to_string_lossy().into_owned(),
                name: tidy_name(&file),
                generic: String::new(),
                also: vec![file.clone()],
                icon: String::new(),
                from: From::Installed,
                path: path.clone(),
                actions: Vec::new(),
                start: Start::File(path),
            });
        }
    }
    out
}

pub(crate) fn watched() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = FOLDERS.iter().map(PathBuf::from).collect();
    if let Some(home) = std::env::var_os("HOME") {
        out.push(PathBuf::from(home).join("Applications"));
    }
    out
}

pub(crate) fn runs(path: &Path, file: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if file.ends_with(".app") {
        return path.is_dir();
    }
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(crate) fn described(_: &Path) -> Option<String> {
    None
}

pub(crate) fn start(how: &Start, _id: &str) -> std::io::Result<()> {
    let mut command = match how {
        Start::File(path) if path.extension().is_some_and(|e| e == "app") => {
            let mut c = Command::new("open");
            c.arg("-a").arg(path);
            c
        }
        Start::File(path) => {
            let mut c = Command::new(path);
            if let Some(dir) = path.parent() {
                c.current_dir(dir);
            }
            c
        }
        Start::Words { words, .. } => {
            let Some((program, args)) = words.split_first() else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "nothing to run",
                ));
            };
            let mut c = Command::new(program);
            c.args(args);
            c
        }
        Start::Packaged(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "a packaged Windows app",
            ));
        }
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
