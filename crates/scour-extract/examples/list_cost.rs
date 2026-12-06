//! What listing a file costs, and how many rows it gives: each file given is
//! listed as the service lists it for the preview. With `--show`, each
//! sheet's name and its first rows as well.
//!
//!     cargo run --release -p scour-extract --example list_cost -- [--show] FILE...

fn main() {
    let show = std::env::args().any(|a| a == "--show");
    for path in std::env::args().skip(1).filter(|a| a != "--show") {
        let start = std::time::Instant::now();
        let listed = scour_extract::listing_of(std::path::Path::new(&path));
        let took = start.elapsed().as_secs_f64() * 1e3;
        match listed {
            Ok(flow) => {
                let (rows, cut) = match flow.blocks.first() {
                    Some(scour_flow::Block::Sheet(s)) => (s.rows.len().saturating_sub(1), s.cut),
                    _ => (0, false),
                };
                println!(
                    "{took:>9.2} ms  {rows:>6} rows{}  {} sheets  {path}",
                    if cut { " (cut)" } else { "" },
                    flow.blocks.len()
                );
                if show {
                    for b in &flow.blocks {
                        if let scour_flow::Block::Sheet(s) = b {
                            println!("  ── {}", s.name);
                            for r in s.rows.iter().take(14) {
                                let cells: Vec<&str> = r.cells.iter().map(|c| c.text.as_str()).collect();
                                println!("     {}", cells.join(" │ "));
                            }
                        }
                    }
                }
            }
            Err(e) => println!("{took:>9.2} ms  failed: {e}  {path}"),
        }
    }
}
