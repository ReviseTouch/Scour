//! `SCOUR_PHONE_SNAP=/path.ppm`: the phone's window drawn with no window at
//! all, by the software renderer into memory, and written as a plain PPM —
//! nothing appears on the desktop it runs on. `SCOUR_PHONE_QUERY` types a
//! query, `SCOUR_PHONE_PAGE=1` opens the settings, `SCOUR_PHONE_HOLD=0`
//! holds the first application shown, `SCOUR_PHONE_SCALE` sets the density.
//! `SCOUR_PHONE_PAGE=2` opens the file manager: at its places, or at the
//! folder `SCOUR_PHONE_FILES` names (`bin` for the bin), the rows
//! `SCOUR_PHONE_CHOOSE` lists (`0,2`) chosen, and with `SCOUR_PHONE_SPLIT`
//! two panes; `SCOUR_PHONE_MENU` opens the folder's menu.
//! `SCOUR_PHONE_PAGE=3` opens the "+" page.

use crate::Phone;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, PlatformError, Rgb8Pixel};
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    began: Instant,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.began.elapsed()
    }
}

pub(crate) fn shoot(path: &str) -> Result<(), PlatformError> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless {
        window: window.clone(),
        began: Instant::now(),
    }))
    .map_err(|e| PlatformError::Other(e.to_string()))?;
    let phone = Phone::new()?;
    let scale: f32 = std::env::var("SCOUR_PHONE_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2.0);
    phone
        .window()
        .dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    let (w, h) = ((390.0 * scale) as u32, (844.0 * scale) as u32);
    phone.window().set_size(PhysicalSize::new(w, h));
    crate::setup(&phone, false);
    // The files asked for here, with no event loop to bring an answer back;
    // the service started in this process waited for, its first walk too.
    if let Ok(q) = std::env::var("SCOUR_PHONE_QUERY") {
        crate::service::start();
        let mut answer = crate::found::search(
            &q,
            "modified",
            0,
            crate::found::PAGE_ROWS,
            crate::found::FIRST_CAP,
        );
        for _ in 0..50 {
            if answer.total > 0 && !answer.reading {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            answer = crate::found::search(
                &q,
                "modified",
                0,
                crate::found::PAGE_ROWS,
                crate::found::FIRST_CAP,
            );
        }
        let crate::found::Answer {
            hits,
            total,
            capped,
            took_us,
            ..
        } = answer;
        let now = crate::now();
        let from = crate::with(|s| {
            let got = hits.len();
            let kept = crate::build_kept(hits, s, now);
            let len = crate::list::length(total, 0, got, crate::list::SPAN, 1);
            s.list.put(0, kept, len);
            s.total = total;
            s.capped = capped;
            s.took_us = took_us;
            s.list.place_bottom()
        });
        if let Some(from) = from {
            phone.set_slot_from(i32::try_from(from).unwrap_or(0));
        }
        crate::show(&phone);
        phone.invoke_scroll_to_bottom();
    }
    match std::env::var("SCOUR_PHONE_PAGE").as_deref() {
        Ok("1") => phone.invoke_menu(),
        Ok("2") => files(&phone),
        Ok("3") => crate::add::fields(&phone),
        _ => {}
    }
    if let Some(at) = std::env::var("SCOUR_PHONE_HOLD")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        phone.invoke_app_held(at);
    }
    phone.show()?;
    slint::platform::update_timers_and_animations();
    let mut pixels = vec![Rgb8Pixel::default(); (w * h) as usize];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, w as usize);
    });
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in &pixels {
        out.extend_from_slice(&[px.r, px.g, px.b]);
    }
    std::fs::write(path, out).map_err(|e| PlatformError::Other(format!("{path}: {e}")))
}

fn files(phone: &Phone) {
    use crate::files;
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    crate::with(|s| {
        let f = &mut s.files;
        match var("SCOUR_PHONE_FILES").as_deref() {
            Some("bin") => files::show_bin(f),
            Some(dir) => files::open_at(f, std::path::Path::new(dir)),
            None => {}
        }
        if var("SCOUR_PHONE_SPLIT").is_some() {
            files::split(f);
        }
        for i in var("SCOUR_PHONE_CHOOSE")
            .unwrap_or_default()
            .split(',')
            .filter_map(|i| i.trim().parse().ok())
        {
            files::held(f, i);
        }
    });
    phone.invoke_files();
    if var("SCOUR_PHONE_MENU").is_some() {
        phone.global::<crate::Explorer>().invoke_menu();
    }
}
