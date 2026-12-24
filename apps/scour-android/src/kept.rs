//! The text of documents the service keeps, so a second search inside them
//! opens no file: how much is kept and where, the size it may grow to, and
//! forgetting it. The service's own cache (`scourd::documents`), in the
//! app's data folder like the index.

use crate::{Phone, found, with};
use scour_proto::{Request, Response};
use slint::ComponentHandle;

/// The sizes the settings offer, in megabytes; the service's default among
/// them.
pub(crate) const SIZES: [u32; 3] = [256, 1024, 4096];

/// Maximum uncompressed size unpacked for `.zip` member preview, in megabytes.
pub(crate) const ZIP_PREVIEW_SIZES: [u32; 4] = [4, 16, 64, 256];

/// What the service said of its cache.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    pub on: bool,
    pub dir: String,
    pub max_mb: u32,
    pub documents: u64,
    /// Compressed, on disk.
    pub disk: u64,
    pub zip_preview_max_mb: u32,
}

fn ask() -> Option<Kept> {
    let zip_preview_max_mb = match found::pool().call(Request::Settings {}) {
        Ok(Response::Settings(s)) => s.zip_preview_max_mb,
        _ => 0,
    };
    crate::archive_extract::set_preview_limit_mb(zip_preview_max_mb);
    match found::pool().call(Request::Texts {}) {
        Ok(Response::Texts {
            on,
            dir,
            max_mb,
            documents,
            disk,
            ..
        }) => Some(Kept {
            on,
            dir,
            max_mb,
            documents,
            disk,
            zip_preview_max_mb,
        }),
        _ => None,
    }
}

/// Asked on a thread; the settings drawn again with it.
pub(crate) fn load(w: &Phone) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let kept = ask();
        if let Some(k) = &kept {
            scour_core::note!(
                "scour: documents' text kept: {} ({} documents, {} bytes, at most {} MB) in {}",
                if k.on { "on" } else { "off" },
                k.documents,
                k.disk,
                k.max_mb,
                k.dir
            );
        }
        let _ = weak.upgrade_in_event_loop(move |w| {
            with(|s| s.kept = kept);
            crate::settings_page(&w);
        });
    });
}

/// The size it may grow to, in megabytes.
pub(crate) fn resize(w: &Phone, mb: u32) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let _ = found::pool().call(Request::SetSettings {
            change: scour_settings::Change {
                texts_max_mb: Some(mb),
                ..Default::default()
            },
        });
        let _ = weak.upgrade_in_event_loop(|w| load(&w));
    });
}

/// Maximum uncompressed size unpacked for `.zip` member preview, in megabytes.
pub(crate) fn set_zip_preview_max(w: &Phone, mb: u32) {
    let stored = if mb == 16 { 0 } else { mb };
    crate::archive_extract::set_preview_limit_mb(stored);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let _ = found::pool().call(Request::SetSettings {
            change: scour_settings::Change {
                zip_preview_max_mb: Some(stored),
                ..Default::default()
            },
        });
        let _ = weak.upgrade_in_event_loop(|w| load(&w));
    });
}

/// Sync the `.zip` preview size limit from the service once it is listening.
pub(crate) fn sync_limits() {
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed() < PATIENCE {
            if let Ok(Response::Settings(s)) = found::pool().call(Request::Settings {}) {
                crate::archive_extract::set_preview_limit_mb(s.zip_preview_max_mb);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

/// How long telling the service waits for one that is still starting.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// The service told a setting, waited for while it is still starting and
/// while `wanted` says so; whether it took it.
pub(crate) fn tell(change: &scour_settings::Change, wanted: impl Fn() -> bool) -> bool {
    let start = std::time::Instant::now();
    while wanted() && start.elapsed() < PATIENCE {
        let change = change.clone();
        if found::pool().call(Request::SetSettings { change }).is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

/// The service told whether to read documents ahead, on a thread: at each
/// start, since the phone's setting is the one kept, and when it changes.
/// The service reads only on the charger (`service::start`).
pub(crate) fn ahead(on: bool) {
    std::thread::spawn(move || {
        let change = scour_settings::Change {
            texts_ahead: Some(on),
            ..Default::default()
        };
        tell(&change, || true);
    });
}

/// Every kept text forgotten: the next search inside reads the files again.
pub(crate) fn forget(w: &Phone) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let _ = found::pool().call(Request::ForgetTexts {});
        let _ = weak.upgrade_in_event_loop(|w| load(&w));
    });
}

/// What was read written out now, on a thread: Android stops an app
/// without warning, and the service writes on its own only every few
/// minutes. The blocks the reading opened are let go of with it: the next
/// search opens them again in a few milliseconds, and they held 14 MiB of
/// the phone's memory meanwhile (heapprofd, 7 December).
pub(crate) fn write() {
    std::thread::spawn(|| {
        scourd::keep_texts();
        scourd::let_go_of_texts();
    });
}
