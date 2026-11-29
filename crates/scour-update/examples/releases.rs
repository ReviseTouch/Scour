//! Ask GitHub now and say what it answered: `cargo run -p scour-update
//! --example releases [running version]`.

fn main() {
    let running = std::env::args()
        .nth(1)
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    let t = std::time::Instant::now();
    match scour_update::ask(&format!("Scour/{}", env!("CARGO_PKG_VERSION"))) {
        Ok(newest) => println!(
            "newest {} at {} ({:?}); newer than {running}: {}",
            newest.version,
            newest.url,
            t.elapsed(),
            scour_update::newer(&running, &newest.version)
        ),
        Err(e) => println!("no answer ({:?}): {e}", t.elapsed()),
    }
}
