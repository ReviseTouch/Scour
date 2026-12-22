//! `psd_look [--side=N] [--out=DIR] FILE…`: each file's composite, how long
//! it took and how large it came out, or why not and whether a thumbnail
//! stands in. With `--out`, the pictures as PPM, over grey.

use std::io::{BufReader, Write};
use std::time::Instant;

fn main() {
    let mut side = 1024;
    let mut out = None;
    for (n, arg) in std::env::args().skip(1).enumerate() {
        if let Some(v) = arg.strip_prefix("--side=") {
            side = v.parse().unwrap_or(side);
            continue;
        }
        if let Some(v) = arg.strip_prefix("--out=") {
            out = Some(std::path::PathBuf::from(v));
            continue;
        }
        let started = Instant::now();
        let read = std::fs::File::open(&arg)
            .map_err(scour_psd::Error::Io)
            .and_then(|f| scour_psd::composite(BufReader::with_capacity(1 << 16, f), side));
        let took = started.elapsed();
        match read {
            Ok(p) => {
                println!(
                    "{:>8.1} ms  {}x{}  {arg}",
                    took.as_secs_f64() * 1000.0,
                    p.width,
                    p.height
                );
                if let Some(dir) = &out {
                    let mut f = std::fs::File::create(dir.join(format!("{n}.ppm"))).unwrap();
                    write!(f, "P6\n{} {}\n255\n", p.width, p.height).unwrap();
                    // Over grey, so a transparency shows.
                    let over = |v: u8, a: u8| {
                        ((u32::from(v) * u32::from(a) + 136 * (255 - u32::from(a))) / 255) as u8
                    };
                    let rgb: Vec<u8> = p
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|c| [over(c[0], c[3]), over(c[1], c[3]), over(c[2], c[3])])
                        .collect();
                    f.write_all(&rgb).unwrap();
                }
            }
            Err(e) => {
                let thumb = std::fs::File::open(&arg)
                    .ok()
                    .and_then(|f| scour_psd::thumbnail(BufReader::new(f)).ok().flatten());
                let said = match thumb {
                    Some(t) => format!("thumbnail {} bytes", t.jpeg.len()),
                    None => "no thumbnail".to_owned(),
                };
                println!(
                    "{:>8.1} ms  {e} ({said})  {arg}",
                    took.as_secs_f64() * 1000.0
                );
            }
        }
    }
}
