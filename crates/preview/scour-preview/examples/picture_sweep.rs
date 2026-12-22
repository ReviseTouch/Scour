//! Every path given, one a line on stdin, drawn as a preview would draw it:
//! what came out, how long it took, and whether it panicked. The way the
//! readers in `picture` are run over a corpus — malformed files included.
//!
//! `scour search ext:raf -n 50 --json | jq -r '…' | cargo run --example picture_sweep -- 1024`

use std::io::BufRead as _;
use std::time::Instant;

fn main() {
    let side: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1024);
    for line in std::io::stdin().lock().lines() {
        let Ok(path) = line else { break };
        let p = std::path::PathBuf::from(path.trim());
        if !p.is_file() {
            continue;
        }
        let began = Instant::now();
        let sniff = scour_preview::picture::draws_this(&p);
        let got = std::panic::catch_unwind(|| scour_preview::picture::draw(&p, side));
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        let said = match got {
            Ok(Some(img)) => format!("{}x{}", img.width, img.height),
            Ok(None) => "none".to_owned(),
            Err(_) => "PANIC".to_owned(),
        };
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        println!(
            "{ext}\t{}\t{said}\t{ms:.1}ms\t{}",
            if sniff { "is" } else { "not" },
            p.display()
        );
    }
}
