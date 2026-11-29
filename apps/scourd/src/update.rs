//! A newer release, looked for once a day unless the person said not to. The
//! answer is kept beside the settings, so a service started again does not
//! ask again, and every face is told in the status.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use scour_update::{Checked, Release};

use crate::handle::Kept;

const FILE: &str = "update.json";
/// After start, the service's own work first.
const FIRST: Duration = Duration::from_secs(60);
/// The setting and the day are looked at again this often, or at once when
/// the setting is turned on.
const LOOK: Duration = Duration::from_secs(3600);

/// The version compared: this build's, or `SCOUR_UPDATE_AS` to try the
/// notice against the releases that are out.
fn running() -> String {
    std::env::var("SCOUR_UPDATE_AS").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned())
}

fn on(kept: &Kept) -> bool {
    !kept
        .settings
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .updates_off
}

/// Runs for the life of the service: one wake an hour, and one request a day
/// while the setting is on.
pub fn start(kept: Arc<Kept>) {
    let (wake, woken) = mpsc::channel();
    *kept.update_wake.lock().unwrap_or_else(|p| p.into_inner()) = Some(wake);
    let _ = std::thread::Builder::new()
        .name("scourd-update".into())
        .spawn(move || {
            let path = kept.dir.join(FILE);
            let running = running();
            // What an earlier run found is said at once.
            if let Some(checked) = Checked::load(&path) {
                publish(&kept, checked.newer_than(&running));
            }
            let _ = woken.recv_timeout(FIRST);
            loop {
                if on(&kept) {
                    let mut checked = Checked::load(&path).unwrap_or_default();
                    if checked.due(scour_update::now()) {
                        match scour_update::ask(&format!("Scour/{}", env!("CARGO_PKG_VERSION"))) {
                            Ok(newest) => {
                                checked = Checked {
                                    at: scour_update::now(),
                                    newest,
                                };
                                if let Err(e) = checked.save(&path) {
                                    scour_core::note!(
                                        "scourd: the release found was not kept: {e}"
                                    );
                                }
                            }
                            // Asked again within the hour; nothing said meanwhile.
                            Err(e) => {
                                scour_core::note!("scourd: no answer about a newer release: {e}")
                            }
                        }
                    }
                    publish(&kept, checked.newer_than(&running));
                }
                match woken.recv_timeout(LOOK) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
}

fn publish(kept: &Kept, newer: Option<&Release>) {
    *kept.newer.lock().unwrap_or_else(|p| p.into_inner()) = newer.cloned();
}

/// The look turned on: done now, not within the hour.
pub fn wake(kept: &Kept) {
    if let Some(wake) = kept
        .update_wake
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
    {
        let _ = wake.send(());
    }
}

/// `status` with the newer release in it, while the setting is on.
pub fn told(kept: &Kept, mut status: scour_core::Status) -> scour_core::Status {
    if on(kept)
        && let Some(release) = kept
            .newer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
    {
        status.newer = release.version.clone();
        status.newer_url = release.url.clone();
    }
    status
}
