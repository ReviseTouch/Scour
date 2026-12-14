//! The programs a preview may hand a file to, found on `PATH`.

/// The desktop's own quick-look command, if one is installed: GNOME's `sushi` or
/// macOS `qlmanage`. Found on `PATH`, not from `XDG_CURRENT_DESKTOP`.
pub fn quicklook(chosen: Option<&str>) -> Option<Vec<String>> {
    if let Some(cmd) = chosen {
        let parts: Vec<String> = cmd.split_whitespace().map(str::to_owned).collect();
        return (!parts.is_empty()).then_some(parts);
    }
    const CANDIDATES: &[&[&str]] = &[
        // `-p` previews; without it qlmanage writes thumbnails into the cwd.
        &["qlmanage", "-p"],
        // GNOME, Cinnamon, and GTK quick-look viewers.
        &["sushi"],
        &["gnome-sushi"],
        &["nemo-preview"],
        &["gloobus-preview"],
        &["QuickLook.exe"],
    ];
    if let Some(found) = CANDIDATES
        .iter()
        .find(|c| on_path(c[0]))
        .map(|c| c.iter().map(|s| (*s).to_owned()).collect())
    {
        return Some(found);
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let ql = std::path::PathBuf::from(local).join(r"Programs\QuickLook\QuickLook.exe");
        if ql.is_file() {
            return Some(vec![ql.to_string_lossy().into_owned()]);
        }
    }
    None
}

/// Is this program on `PATH`? A lookup, never a shell — a shell would take the
/// name as a script.
fn on_path(name: &str) -> bool {
    find_on_path(name).is_some()
}

pub(crate) fn find_on_path(name: &str) -> Option<std::path::PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|p| {
            p.is_file() && {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::metadata(p)
                        .map(|m| m.permissions().mode() & 0o111 != 0)
                        .unwrap_or(false)
                }
                #[cfg(not(unix))]
                {
                    true
                }
            }
        })
}

/// Run a preview helper subprocess with a wall-clock timeout and bounded stdout,
/// killing the child if it hangs or exceeds `max_stdout` bytes.
pub(crate) fn run_bounded(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
    max_stdout: usize,
) -> Option<Vec<u8>> {
    use std::io::Read as _;
    use std::process::Stdio;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout)
            .take((max_stdout as u64).saturating_add(1))
            .read_to_end(&mut buf);
        buf
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().ok()?;
    (status?.success() && out.len() <= max_stdout).then_some(out)
}
