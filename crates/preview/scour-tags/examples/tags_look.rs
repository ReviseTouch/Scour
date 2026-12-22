//! What `scour-tags` reads in each file named, and how long it took:
//! `cargo run -p scour-tags --example tags_look -- FILE…`

fn main() {
    for arg in std::env::args().skip(1) {
        let start = std::time::Instant::now();
        let got = scour_tags::read(std::path::Path::new(&arg));
        let took = start.elapsed();
        println!("{arg}  ({:.2} ms)", took.as_secs_f64() * 1000.0);
        match got {
            Ok(mut info) => {
                let picture = info.picture.take();
                if let Some(l) = info.lyrics.as_mut() {
                    l.truncate(60);
                }
                println!("  {info:?}");
                if let Some(p) = picture {
                    println!("  picture: {} {} bytes", p.mime, p.data.len());
                }
            }
            Err(e) => println!("  error: {e}"),
        }
    }
}
