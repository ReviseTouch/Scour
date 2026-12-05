//! `SCOUR_PHONE_SNAP=/path.ppm`: the phone's window drawn with no window at
//! all, by the software renderer into memory, and written as a plain PPM —
//! nothing appears on the desktop it runs on. `SCOUR_PHONE_QUERY` types a
//! query, `SCOUR_PHONE_PAGE=1` opens the settings, `SCOUR_PHONE_HOLD=0`
//! holds the first application shown, `SCOUR_PHONE_SCALE` sets the density.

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
    slint::platform::set_platform(Box::new(Headless { window: window.clone(), began: Instant::now() }))
        .map_err(|e| PlatformError::Other(e.to_string()))?;
    let phone = Phone::new()?;
    let scale: f32 = std::env::var("SCOUR_PHONE_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(2.0);
    phone.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    let (w, h) = ((390.0 * scale) as u32, (844.0 * scale) as u32);
    phone.window().set_size(PhysicalSize::new(w, h));
    crate::setup(&phone, false);
    if std::env::var("SCOUR_PHONE_PAGE").as_deref() == Ok("1") {
        phone.invoke_menu();
    }
    if let Some(at) = std::env::var("SCOUR_PHONE_HOLD").ok().and_then(|v| v.parse().ok()) {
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
