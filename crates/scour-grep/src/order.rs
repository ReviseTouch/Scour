//! In what order one disk's files are read: `surefoot::order` decides — a
//! large set on a spinning disk where each file lies, by path off Linux — and
//! this hands it the files. `SCOUR_GREP_ORDER` (`given`, `path`, `physical`)
//! overrides it, for measuring. `docs/MEASUREMENTS.md`.

use surefoot::Medium;
pub use surefoot::order::Order;

use crate::scan::File;

/// What a lane of `files`, the ones `list` names, on `medium` is read in.
pub(crate) fn of(medium: Medium, files: &[File], list: &[usize]) -> Order {
    if let Some(forced) = std::env::var("SCOUR_GREP_ORDER")
        .ok()
        .and_then(|v| Order::named(&v))
    {
        return forced;
    }
    let bytes: u64 = list.iter().filter_map(|&i| files[i].size).sum();
    Order::of(medium, list.len(), bytes)
}

/// Put `list`, indices into `files`, in `order`.
pub(crate) fn arrange(order: Order, files: &[File], list: &mut [usize]) {
    surefoot::order::arrange(order, list, |&i| files[i].path.as_path());
}
