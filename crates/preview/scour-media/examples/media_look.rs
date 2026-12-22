//! `media_look [--fit=WxH] [--play=SECONDS] [--out=DIR] FILE…`: each file
//! opened, played muted for a while, sought to its middle, and what came of
//! it: how long it took to open and to show its first picture, its length,
//! the pictures' size and how many came. With `--out`, the last picture as
//! PPM.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn main() {
    let (mut fit, mut secs, mut out) = ((640u32, 360u32), 2.0f64, None::<PathBuf>);
    for (n, arg) in std::env::args().skip(1).enumerate() {
        if let Some(v) = arg.strip_prefix("--fit=") {
            if let Some((w, h)) = v.split_once('x') {
                fit = (w.parse().unwrap_or(fit.0), h.parse().unwrap_or(fit.1));
            }
            continue;
        }
        if let Some(v) = arg.strip_prefix("--play=") {
            secs = v.parse().unwrap_or(secs);
            continue;
        }
        if let Some(v) = arg.strip_prefix("--out=") {
            out = Some(PathBuf::from(v));
            continue;
        }
        let started = Instant::now();
        let p = scour_media::Player::open(Path::new(&arg), fit);
        p.set_muted(true);
        // As the window does: play asked for before it has opened.
        if std::env::var_os("MEDIA_PLAY_AT_ONCE").is_some() {
            p.play();
        }
        let (mut first, mut frames, mut last) = (None, 0u32, None);
        let mut keep = |f: Option<scour_media::Frame>, first: &mut Option<Duration>| {
            if let Some(f) = f {
                frames += 1;
                first.get_or_insert(started.elapsed());
                last = Some(f);
            }
        };
        let deadline = started + Duration::from_secs(10);
        while !(p.status().ready || p.status().failed.is_some()) && Instant::now() < deadline {
            keep(p.take_frame(), &mut first);
            std::thread::sleep(Duration::from_millis(5));
        }
        let opened = started.elapsed();
        if let Some(why) = p.status().failed {
            println!("{arg}\n  failed after {opened:.0?}: {why:?}");
            continue;
        }
        p.play();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs_f64(secs) {
            keep(p.take_frame(), &mut first);
            std::thread::sleep(Duration::from_millis(5));
        }
        let s = p.status();
        let played = s.position;
        if let Some(d) = s.duration {
            p.seek(d / 2);
        }
        std::thread::sleep(Duration::from_millis(300));
        let after_seek = p.status().position;
        let length = s.duration.map(scour_media::clock).unwrap_or("?".into());
        println!(
            "{arg}\n  opened {opened:.0?}, first picture {first:.0?}, length {length}, \
             pictures {:?}, {frames} in {secs} s, played to {:.2?}, sought to {:.2?}, missing {:?}",
            s.video, played, after_seek, s.missing,
        );
        if let (Some(dir), Some(f)) = (&out, &last) {
            let mut file = std::fs::File::create(dir.join(format!("{n}.ppm"))).unwrap();
            write!(file, "P6\n{} {}\n255\n", f.width, f.height).unwrap();
            let rgb: Vec<u8> = f
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[1], c[2]])
                .collect();
            file.write_all(&rgb).unwrap();
        }
    }
}
