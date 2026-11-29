//! A sound's waveform as the window would draw it, and how long it took:
//! `cargo run -p scour-media --example wave_look -- FILE…`

fn main() {
    let stop = std::sync::atomic::AtomicBool::new(false);
    for arg in std::env::args().skip(1) {
        let start = std::time::Instant::now();
        let wave = scour_media::waveform(std::path::Path::new(&arg), 64, &stop);
        let took = start.elapsed().as_secs_f64() * 1000.0;
        let bars: String = wave.as_deref().map_or_else(
            || "none".to_owned(),
            |w| {
                w.iter()
                    .map(|v| {
                        [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(v * 8.0).round() as usize]
                    })
                    .collect()
            },
        );
        println!("{took:8.1} ms  {bars}  {arg}");
    }
}
