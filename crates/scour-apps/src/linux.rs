//! Linux: the desktop's entries, started in a scope of their own.

use super::*;
use std::process::{Command, Stdio};

pub(crate) fn installed() -> Vec<App> {
    let desktops = current_desktops();
    scour_openers::entries()
        .into_iter()
        .filter(|e| shown_here(&e.only_in, &e.not_in, &desktops))
        .map(|e| {
            let from = from_path(&e.path);
            let mut also = Vec::new();
            if e.english != e.name {
                also.push(e.english.clone());
            }
            also.extend(e.keywords.iter().cloned());
            if let Some(stem) = e.id.strip_suffix(".desktop") {
                also.push(stem.to_owned());
            }
            let actions = e
                .actions
                .iter()
                .map(|(name, exec)| Action {
                    name: name.clone(),
                    start: Start::Words {
                        words: scour_openers::command_alone(exec),
                        terminal: e.terminal,
                    },
                })
                .collect();
            App {
                id: e.id.clone(),
                name: e.name.clone(),
                generic: e.generic.clone(),
                also,
                icon: e.icon.clone(),
                from,
                path: e.path.clone(),
                actions,
                start: Start::Words {
                    words: scour_openers::command_alone(&e.exec),
                    terminal: e.terminal,
                },
            }
        })
        .collect()
}

pub(crate) fn watched() -> Vec<PathBuf> {
    scour_openers::entry_dirs()
}

/// The desktops this session says it is, `ubuntu:GNOME` read as two.
fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `OnlyShowIn` and `NotShowIn` against this session's desktops. A session
/// that names none is shown everything but what is meant only elsewhere.
pub(crate) fn shown_here(only: &[String], not: &[String], here: &[String]) -> bool {
    let named = |list: &[String]| {
        list.iter()
            .any(|d| here.iter().any(|h| h.eq_ignore_ascii_case(d)))
    };
    (only.is_empty() || named(only)) && !named(not)
}

/// Flatpak and Snap put their entries where only they do.
pub(crate) fn from_path(path: &Path) -> From {
    let p = path.to_string_lossy();
    if p.contains("/flatpak/exports/") {
        From::Flatpak
    } else if p.starts_with("/var/lib/snapd/") {
        From::Snap
    } else {
        From::Installed
    }
}

/// An AppImage, or any file with an execute bit.
pub(crate) fn runs(path: &Path, file: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file()
        && (file.to_ascii_lowercase().ends_with(".appimage") || meta.permissions().mode() & 0o111 != 0)
}

pub(crate) fn described(_: &Path) -> Option<String> {
    None
}

pub(crate) fn start(how: &Start, id: &str) -> std::io::Result<()> {
    let (words, cwd) = match how {
        Start::Words { words, terminal } => {
            let words = if *terminal {
                in_terminal(words).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal to run it in")
                })?
            } else {
                words.clone()
            };
            (words, None)
        }
        Start::File(path) => (
            vec![path.to_string_lossy().into_owned()],
            path.parent().map(Path::to_path_buf),
        ),
        Start::Packaged(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "a packaged Windows app",
            ));
        }
    };
    let Some(program) = words.first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "nothing to run",
        ));
    };
    if find(program).is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{program} is not there"),
        ));
    }
    let mut command = match find("systemd-run").filter(|_| user_manager()) {
        // **A scope of its own**: started from Scour, a program is otherwise
        // in Scour's cgroup — and Scour, opened by a desktop key, is often in
        // the settings daemon's, which takes everything in it down when it
        // restarts.
        Some(run) => {
            let mut c = Command::new(run);
            c.args(["--user", "--scope", "--quiet", "--collect"])
                .arg(format!("--unit={}", unit_name(id)))
                .arg("--")
                .args(&words);
            c
        }
        None => {
            let mut c = Command::new(program);
            c.args(&words[1..]);
            c
        }
    };
    use std::os::unix::process::CommandExt;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    match cwd.or_else(|| std::env::var_os("HOME").map(PathBuf::from)) {
        Some(dir) => {
            command.current_dir(dir);
        }
        None => {}
    }
    let mut child = command.spawn()?;
    // Reaped when it ends, so a window kept open all day collects no zombies.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Whether this session has a user manager to ask: `systemd-run` without
/// one fails after it was spawned, and the program would never start.
fn user_manager() -> bool {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .is_some_and(|d| d.join("systemd/private").exists())
}

/// `app-scour-firefox-1234-5.scope`: the desktop's own way of naming one
/// application's processes, unique per start.
pub(crate) fn unit_name(id: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NTH: AtomicU32 = AtomicU32::new(0);
    let base = id.rsplit('/').next().unwrap_or(id);
    let base = base.strip_suffix(".desktop").unwrap_or(base);
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    format!(
        "app-scour-{clean}-{}-{}.scope",
        std::process::id(),
        NTH.fetch_add(1, Ordering::Relaxed)
    )
}

/// A program by its path, or found on `PATH`.
fn find(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let p = PathBuf::from(program);
        return p.is_file().then_some(p);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

/// The command line inside the first terminal this machine has: the
/// freedesktop launcher first, then the desktops' own.
fn in_terminal(words: &[String]) -> Option<Vec<String>> {
    const TERMINALS: &[(&str, &[&str])] = &[
        ("xdg-terminal-exec", &[]),
        ("kgx", &["--"]),
        ("gnome-terminal", &["--"]),
        ("ptyxis", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("foot", &[]),
        ("wezterm", &["start", "--"]),
        ("xterm", &["-e"]),
    ];
    let (program, args) = TERMINALS.iter().find(|(p, _)| find(p).is_some())?;
    let mut out = vec![program.to_string()];
    out.extend(args.iter().map(|a| a.to_string()));
    out.extend(words.iter().cloned());
    Some(out)
}
