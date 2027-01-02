//! Starting: one window per desktop, a crash written down, a display found.

#[cfg(unix)]
use super::*;
#[cfg(unix)]
use slint::ComponentHandle;

/// Write the next panic to a file. `force_capture` is deliberate: backtraces are
/// off unless `RUST_BACKTRACE` is set, and nobody sets it before a crash.
pub(super) fn crash_log(state: &std::path::Path) {
    let file = state.join("gui-crash.log");
    let _ = std::fs::create_dir_all(state);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let when = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let where_ = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "?".into());
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "?".into());
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
        let note = format!(
            "\n=== scour-gui {} · unix {when}\n\
             at        {where_}\n\
             message   {what}\n\
             renderer  SLINT_BACKEND={} \n\
             display   WAYLAND_DISPLAY={} DISPLAY={}\n\
             backtrace\n{}\n",
            env!("CARGO_PKG_VERSION"),
            env("SLINT_BACKEND"),
            env("WAYLAND_DISPLAY"),
            env("DISPLAY"),
            std::backtrace::Backtrace::force_capture(),
        );
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
        {
            let _ = f.write_all(note.as_bytes());
        }
        eprint!("{note}");
        previous(info);
    }));
}

/// Some terminals (Ptyxis among them) start their programs without
/// `WAYLAND_DISPLAY`, so a window opened from the terminal face fell to
/// XWayland, where winit panics in `get_frame_extents_heuristic`. A compositor
/// that answers on its socket is the session's, whatever the variable says.
/// Called before any thread exists, which is what makes `set_var` sound.
#[cfg(target_os = "linux")]
pub(super) fn wayland_found_again() {
    let unset = std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty());
    if !unset || std::env::var_os("SLINT_BACKEND").is_some() {
        return;
    }
    let Some(run) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return;
    };
    let run = std::path::PathBuf::from(run);
    for name in ["wayland-0", "wayland-1"] {
        if std::os::unix::net::UnixStream::connect(run.join(name)).is_ok() {
            // SAFETY: the process has one thread at this point.
            unsafe { std::env::set_var("WAYLAND_DISPLAY", name) };
            return;
        }
    }
}

/// The winit backend with Slint's own text cursor held still. Every field here
/// draws its own caret (`text-cursor-width: 0px`), yet the hidden one flashed
/// on Slint's timer: a redraw every 500 ms for as long as a field had focus,
/// twenty frames in ten idle seconds (2026-11-27). Under a `SLINT_BACKEND`
/// that is not winit's, Slint chooses as it always did.
///
/// `quiet`: a Mac's window started out of sight, at login, does not take the
/// keyboard from whatever is in front, as winit would have it do.
/// Returns whether the main toolbar extends into the native title bar.
pub(super) fn still_caret(quiet: bool, main_window: bool) -> bool {
    use slint::PlatformError;
    use slint::platform::{Clipboard, EventLoopProxy, Platform, WindowAdapter};

    struct Still(i_slint_backend_winit::Backend);

    // **Everything winit's backend answers is handed on**, or Slint quietly
    // falls back to its own defaults: `bind_context` is where it starts
    // watching the desktop's settings (the colour scheme among them), and
    // `click_interval` is the desktop's double-click time.
    impl Platform for Still {
        fn bind_context(
            &self,
            ctx: i_slint_core::SlintContextWeak,
            t: i_slint_core::InternalToken,
        ) {
            self.0.bind_context(ctx, t);
        }
        fn create_window_adapter(&self) -> Result<std::rc::Rc<dyn WindowAdapter>, PlatformError> {
            self.0.create_window_adapter()
        }
        fn run_event_loop(&self) -> Result<(), PlatformError> {
            self.0.run_event_loop()
        }
        fn process_events(
            &self,
            timeout: Option<std::time::Duration>,
            t: i_slint_core::InternalToken,
        ) -> Result<std::ops::ControlFlow<()>, PlatformError> {
            self.0.process_events(timeout, t)
        }
        fn click_interval(&self) -> std::time::Duration {
            self.0.click_interval()
        }
        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            self.0.new_event_loop_proxy()
        }
        fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
            self.0.set_clipboard_text(text, clipboard);
        }
        fn clipboard_text(&self, clipboard: Clipboard) -> Option<String> {
            self.0.clipboard_text(clipboard)
        }
        fn open_url(&self, url: &str) -> Result<(), PlatformError> {
            self.0.open_url(url)
        }
        fn cursor_flash_cycle(&self) -> std::time::Duration {
            std::time::Duration::ZERO
        }
    }

    let chosen = std::env::var("SLINT_BACKEND").unwrap_or_default();
    let renderer = match chosen.as_str() {
        "" | "winit" => None,
        other => match other.strip_prefix("winit-") {
            Some(renderer) => Some(renderer),
            None => return false,
        },
    };
    let mut builder = i_slint_backend_winit::Backend::builder();
    if let Some(name) = renderer {
        builder = builder.with_renderer_name(name);
    }
    #[cfg(target_os = "macos")]
    if quiet {
        use i_slint_backend_winit::winit::platform::macos::EventLoopBuilderExtMacOS;
        let mut events = i_slint_backend_winit::winit::event_loop::EventLoop::with_user_event();
        events.with_activate_ignoring_other_apps(false);
        builder = builder.with_event_loop_builder(events);
    }
    #[cfg(target_os = "macos")]
    if main_window {
        use i_slint_backend_winit::winit::platform::macos::WindowAttributesExtMacOS;
        // `menubar` has its own.
        builder = builder.with_default_menu_bar(false);
        builder = builder.with_window_attributes_hook(|attrs| {
            attrs
                .with_fullsize_content_view(true)
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (quiet, main_window);
    let Ok(backend) = builder.build() else {
        return false;
    };
    slint::platform::set_platform(Box::new(Still(backend))).is_ok()
        && cfg!(target_os = "macos")
        && main_window
}

/// Nothing in Scour moves by itself, and since Slint 1.17 a wheel notch is a
/// 180 ms glide in every `Flickable`. Asking for less motion is the switch
/// Slint has for it: the view moves by the notch at once, as before. After the
/// first component exists, which is when there is a context to ask; on
/// Windows Slint reads the system's preference again whenever the window takes
/// the focus, so [`crate::frame`] asks again then.
pub(crate) fn still_motion() {
    let _ = i_slint_core::with_existing_context(|ctx| {
        ctx.set_motion_preference(i_slint_core::MotionPreference::Reduced);
    });
}

/// The lock a running window holds: a socket beside the service's, removed on
/// exit.
#[cfg(unix)]
pub(super) struct Claim {
    pub(super) listener: std::os::unix::net::UnixListener,
    path: std::path::PathBuf,
}

#[cfg(unix)]
impl Drop for Claim {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Claim the one window, or tell the one that has it to show itself.
///
/// `None` means another window answered and this one should leave. A socket
/// file nobody answers on is a crash's leftover and is taken over.
#[cfg(unix)]
pub(super) fn only_one(service_socket: &str) -> Option<Claim> {
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    let path = std::path::PathBuf::from(format!("{service_socket}.gui"));
    if let Ok(mut other) = UnixStream::connect(&path) {
        let _ = other.write_all(b"show\n");
        return None;
    }
    let _ = std::fs::remove_file(&path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match UnixListener::bind(&path) {
        Ok(listener) => Some(Claim { listener, path }),
        // Without a lock there is still a window; there may just be two.
        Err(_) => {
            let spare = std::env::temp_dir().join(format!("scour-gui-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&spare);
            let listener = UnixListener::bind(&spare).ok()?;
            Some(Claim {
                listener,
                path: spare,
            })
        }
    }
}

/// A window started out of sight asks nothing of one that is open: it waits
/// until that one is closed for good, then takes its place. Before anything
/// of AppKit's, which would put a second Scour in the Dock.
#[cfg(target_os = "macos")]
pub(super) fn wait_turn(service_socket: &str) {
    let path = format!("{service_socket}.gui");
    while std::os::unix::net::UnixStream::connect(&path).is_ok() {
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

/// A second start asking for the window: it says `show`. A connection that
/// says nothing is a window waiting for this one to close, asking only
/// whether it still runs.
#[cfg(unix)]
pub(super) fn answer_the_next_start(
    listener: std::os::unix::net::UnixListener,
    weak: slint::Weak<MainWindow>,
) {
    use std::io::Read;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
            let mut said = [0u8; 4];
            if stream.read_exact(&mut said).is_err() || &said != b"show" {
                continue;
            }
            drop(stream);
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade() {
                    present(&w);
                }
            });
        }
    });
}

/// The window shown, out of the Dock if it was there, and in front with the
/// keyboard.
#[cfg(unix)]
pub(crate) fn present(w: &MainWindow) {
    use i_slint_backend_winit::WinitWindowAccessor;
    #[cfg(target_os = "macos")]
    crate::resident::bring_forward();
    w.window().show().ok();
    w.window().with_winit_window(|ww| {
        ww.set_minimized(false);
        ww.focus_window();
    });
}
