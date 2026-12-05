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

/// What the service said of its cache.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    pub on: bool,
    pub dir: String,
    pub max_mb: u32,
    pub documents: u64,
    /// Compressed, on disk.
    pub disk: u64,
}

fn ask() -> Option<Kept> {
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
/// minutes.
pub(crate) fn write() {
    std::thread::spawn(scourd::keep_texts);
}
