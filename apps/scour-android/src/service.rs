//! The service, on threads of this process: the phone's storage indexed and
//! served on the socket the face asks over, as `scourd` serves a desktop.
//! Its settings are written each start from the disks there are now, so a
//! card put in since is indexed and one taken out is forgotten.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// This process serves the index: a thread of its own runs the service.
static SERVING: AtomicBool = AtomicBool::new(false);

/// Writes the settings and starts the service on a thread of its own. On the
/// desktop only when `SCOUR_PHONE_STORAGE` names a folder to stand in for the
/// phone's storage: the window does not index a whole computer.
///
/// Not when the socket already answers: the launcher's process serves the
/// picker's (docs/ANDROID.md §12), and the picker's the launcher's for as
/// long as it lives — [`again`] takes over when it is gone.
pub(crate) fn start() {
    #[cfg(not(target_os = "android"))]
    if std::env::var_os("SCOUR_PHONE_STORAGE").is_none() {
        return;
    }
    if served() || SERVING.swap(true, Ordering::SeqCst) {
        return;
    }
    let home = scour_device::home();
    let config = home.join("scourd.toml");
    let volumes = scour_device::volumes();
    if let Err(e) = std::fs::create_dir_all(&home)
        .and_then(|()| std::fs::write(&config, settings(&home, &volumes)))
    {
        eprintln!("scour: the service's settings could not be written: {e}");
        SERVING.store(false, Ordering::SeqCst);
        return;
    }
    // PDF, legacy Office and e-mail are read by a program of their own, which
    // the APK carries as a library: the only kind Android lets an app run.
    #[cfg(target_os = "android")]
    scourd::name_extractor(scour_device::programs().join("libscour_extractor.so"));
    // Nothing a phone allows watches its storage, and it was walked whole at
    // each start and once a minute after: MediaStore's count of its changes
    // says when to (docs/ANDROID.md §3).
    #[cfg(target_os = "android")]
    scourd::lasting_pulse(scour_device::media_generation);
    // Reading ahead costs the battery what a search inside would: on a phone
    // only on its charger (docs/ANDROID.md §3).
    #[cfg(target_os = "android")]
    scourd::read_ahead_only_when(scour_device::charging);
    let socket = crate::found::socket();
    let _ = std::thread::Builder::new()
        .name("scourd".into())
        .spawn(move || {
            if let Err(e) = scourd::serve_here(config, socket) {
                eprintln!("scour: the service stopped: {e:#}");
            }
            SERVING.store(false, Ordering::SeqCst);
        });
}

/// The service started here when no one answers on its socket: the process
/// that served it, the picker's, has ended. Asked by the status tick.
pub(crate) fn again() {
    #[cfg(not(target_os = "android"))]
    if std::env::var_os("SCOUR_PHONE_STORAGE").is_none() {
        return;
    }
    if !SERVING.load(Ordering::SeqCst) && !served() {
        eprintln!("scour: no service answers; starting it here");
        start();
    }
}

/// Someone listens on the service's socket. A file left by a process that
/// ended refuses the connection.
fn served() -> bool {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(crate::found::socket()).is_ok()
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// The settings: the index beside the phone's other files, and one source a
/// disk. The phone's own storage is `phone`; a card is named by its folder,
/// which Android names by the card's id, so its rows outlive a reboot.
fn settings(home: &Path, volumes: &[scour_device::Volume]) -> String {
    let mut out = format!("[index]\ndir = {}\n", quoted(&home.join("index")));
    for (i, v) in volumes.iter().enumerate() {
        let name = if !v.removable && i == 0 {
            "phone".to_owned()
        } else {
            let id = v
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!(
                "card-{}",
                id.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .collect::<String>()
            )
        };
        // Nothing watches a phone's storage: it is walked when MediaStore's
        // count of its changes moves, and at a start only if it moved since.
        out.push_str(&format!(
            "\n[[source]]\nname = \"{name}\"\nroots = [{}]\nwatch = false\n",
            quoted(&v.path)
        ));
    }
    out
}

/// A path as a TOML basic string.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_device::Volume;
    use std::path::PathBuf;

    #[test]
    fn each_disk_is_a_source_and_the_settings_read_back() {
        let volumes = [
            Volume {
                label: "Phone".into(),
                path: "/storage/emulated/0".into(),
                removable: false,
            },
            Volume {
                label: "SD".into(),
                path: "/storage/1A2B-3C4D".into(),
                removable: true,
            },
        ];
        let text = settings(Path::new("/data/user/0/x/files"), &volumes);
        let dir = std::env::temp_dir().join(format!("scour-phone-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("scourd.toml");
        std::fs::write(&file, &text).unwrap();
        let config = scour_config::Config::load_from(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(
            config.index.dir,
            PathBuf::from("/data/user/0/x/files/index")
        );
        let names: Vec<&str> = config.sources.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["phone", "card-1A2B3C4D"]);
        assert!(config.sources.iter().all(|s| !s.watch));
        assert_eq!(quoted(&PathBuf::from("a\"b\\c")), "\"a\\\"b\\\\c\"");
    }
}
