//! What taking a document's words costs, file by file, as the extractor
//! takes them for a content search; the slowest last.
//!
//!     cargo run --release -p scour-doctext --example text_cost -- FILE...

fn main() {
    let mut rows: Vec<(f64, usize, String)> = Vec::new();
    for path in std::env::args().skip(1) {
        let p = std::path::Path::new(&path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let Ok(bytes) = std::fs::read(p) else {
            continue;
        };
        let start = std::time::Instant::now();
        let Some(format) = scour_doctext::Format::of(&bytes, &ext) else {
            continue;
        };
        let got = std::panic::catch_unwind(|| scour_doctext::text(&bytes, format, 64 << 20));
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let words = match got {
            Ok(scour_doctext::Text::Words(w)) => w.len(),
            _ => 0,
        };
        rows.push((ms, bytes.len(), path));
        let _ = words;
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = rows.iter().map(|r| r.0).sum();
    let n = rows.len().max(1);
    println!(
        "{} files, {:.0} ms in all, median {:.1} ms",
        rows.len(),
        total,
        rows[n / 2].0
    );
    for (ms, len, path) in rows.iter().rev().take(12) {
        println!("{ms:9.1} ms {:8.1} MB  {path}", *len as f64 / 1e6);
    }
}
