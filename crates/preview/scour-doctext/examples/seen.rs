//! What a preview shows of each file named, as text or, with `--html`, as
//! the page a browser draws.

use std::io::{Read as _, Seek as _, SeekFrom};

const END: u64 = 8 << 20;

fn main() {
    let mut html = false;
    for path in std::env::args().skip(1) {
        if path == "--html" {
            html = true;
            continue;
        }
        let mut file = std::fs::File::open(&path).expect("a file");
        let len = file.metadata().expect("its size").len();
        let mut bytes = Vec::new();
        if len <= 2 * END {
            file.read_to_end(&mut bytes).expect("its bytes");
        } else {
            (&mut file)
                .take(END)
                .read_to_end(&mut bytes)
                .expect("its start");
            file.seek(SeekFrom::End(-(END as i64))).expect("its end");
            file.read_to_end(&mut bytes).expect("its end");
        }
        let began = std::time::Instant::now();
        let flow = scour_doctext::seen(&bytes, len).bounded();
        let took = began.elapsed().as_secs_f64() * 1e3;
        if html {
            let locale = scour_flow::Locale::of("en");
            println!(
                "{}",
                scour_flow::html(&flow, &locale, &scour_flow::Marks::new::<&str>(&[]))
            );
        } else {
            println!("== {path} ({len} bytes, {took:.1} ms)\n{}", flow.text());
        }
    }
}
