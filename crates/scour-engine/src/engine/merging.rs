//! Merging segments beside the worker: what is written down goes on being
//! read and changed while eight million rows are built into one segment.

use super::*;

/// Merge on a thread of its own, one merge at a time.
pub(super) fn start(shared: &Arc<Shared>, level: Maintenance, intake: &mut Intake) {
    wait(shared, intake);
    let index = Arc::clone(shared);
    let thread = std::thread::Builder::new()
        .name("scour-merge".into())
        .spawn(move || match index.index.maintain(level) {
            Ok(_) => index.touched(),
            Err(e) => scour_core::note!("scourd: maintenance failed: {e}"),
        });
    *shared.merging.lock() = thread.ok();
}

pub(super) fn is_busy(shared: &Shared) -> bool {
    shared
        .merging
        .lock()
        .as_ref()
        .is_some_and(|t| !t.is_finished())
}

/// Wait for the merge under way, taking changes in meanwhile. Before a whole
/// walk: its marks stand on the segments, and a merge that ends under them is
/// thrown away.
pub(super) fn wait(shared: &Shared, intake: &mut Intake) {
    while is_busy(shared) && !shared.stop.load(Ordering::Relaxed) {
        if intake.is_full() {
            std::thread::sleep(Duration::from_millis(100));
        } else if let Ok(c) = intake.changes.recv_timeout(Duration::from_millis(100)) {
            intake.during_a_walk(shared, *c);
        }
    }
}
