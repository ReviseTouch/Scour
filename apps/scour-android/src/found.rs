//! The files a query finds, asked of the service over its socket as every
//! face asks it, and drawn as rows above the applications: newest first, the
//! newest lowest, nearest the thumb.

use crate::FileRow;
use crate::text::Words;
use scour_client::Pool;
use scour_core::{Hit, Page, SortKey};
use scour_proto::{Request, Response};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Rows a query shows; more is a scroll the phone does not need for "where
/// is that file".
pub(crate) const ROWS: u32 = 40;

/// The last query asked; an answer to an older one is dropped.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The service's socket, beside the phone's other files.
pub(crate) fn socket() -> String {
    scour_device::home()
        .join("scourd.sock")
        .to_string_lossy()
        .into_owned()
}

fn pool() -> Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(Pool::new(socket(), 2)))
        .clone()
}

/// Asks for `query`'s files on a thread; `done` gets them, and the total,
/// unless a newer query was asked meanwhile. A service that does not answer
/// is no files.
pub(crate) fn ask(query: String, done: impl FnOnce(Vec<Hit>, u64) + Send + 'static) {
    let asked = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let (hits, total) = search(query);
        if ASKED.load(Ordering::SeqCst) == asked {
            done(hits, total);
        }
    });
}

/// The same question, answered on this thread.
pub(crate) fn search(query: String) -> (Vec<Hit>, u64) {
    let request = Request::Search {
        query,
        sort: SortKey::Modified,
        descending: true,
        page: Page {
            offset: 0,
            limit: ROWS,
            count_cap: 1000,
        },
    };
    match pool().call(request) {
        Ok(Response::Search(r)) => (r.hits, r.total),
        _ => (Vec::new(), 0),
    }
}

/// A hit as a row: its name, then its folder and size.
pub(crate) fn row(hit: &Hit, w: &Words, volumes: &[scour_device::Volume]) -> FileRow {
    let path = std::path::Path::new(&hit.path);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| hit.path.clone());
    let folder = crate::files::shown(
        &path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        volumes,
    );
    let mark = scour_ui::format::decimal_mark(if w.comma() { "tr" } else { "en" });
    let detail = if hit.is_dir {
        folder
    } else {
        format!(
            "{folder} · {}",
            scour_ui::format::size(u64::try_from(hit.meta.size).unwrap_or(0), mark)
        )
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    FileRow {
        name: name.as_str().into(),
        detail: detail.into(),
        dir: hit.is_dir,
        badge: scour_ui::format::badge_of(&name).into(),
        tint: crate::files::tint(&ext, hit.is_dir),
        chosen: false,
        fill: -1.0,
    }
}
