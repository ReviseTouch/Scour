//! An index of made-up files, for measuring at a size this machine lacks.
//!
//! `cargo run --release -p scour-index-native --example synthetic -- DIR ENTRIES`

use scour_core::{Change, Index, Maintenance};
use scour_index_native::NativeIndex;
use scour_mock::{MockOptions, generate};

/// Entries made at once: all of them together would not fit a small machine.
const PART: usize = 1_000_000;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let wanted: usize = args.next().and_then(|n| n.parse().ok()).expect("a count");
    let index = NativeIndex::open_or_create(std::path::Path::new(&dir)).expect("create");
    for (part, files) in (0..wanted.div_ceil(PART)).map(|p| (p, PART.min(wanted - p * PART))) {
        let made = generate(&MockOptions {
            files,
            seed: part as u64 + 1,
            ..Default::default()
        });
        // Each part under a folder of its own, or the parts are one another's paths.
        let mut changes = made.entries.into_iter().map(|mut e| {
            e.path = format!("/disk{part}{}", e.path);
            Change::Upsert(e)
        });
        index.apply(&mut changes).expect("apply");
        index.commit().expect("commit");
    }
    index.maintain(Maintenance::Compact).expect("compact");
    let stats = index.stats().expect("stats");
    println!(
        "{} entries, {} segments, {} MB",
        stats.entries,
        stats.segments,
        stats.bytes_on_disk / 1_000_000
    );
}
