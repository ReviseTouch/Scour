//! Windows: the key that opens Scour, held by a small listener in the session
//! (`scour-gui --keys`, started at login by a Run value) rather than by
//! Explorer, which started Scour three seconds after it was pressed. A press
//! brings the open window forward, or starts one; a second start of the
//! window does the same and leaves, so there is one window, as on Linux.

use std::ffi::c_void;
use std::process::Command;

use windows::Win32::Foundation::{FALSE, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GetPropW, IsIconic, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, SetPropW, ShowWindow,
};
use windows::core::{BOOL, HSTRING};

/// The property the one window carries, for a second start to find it by.
const MARK: &str = "ScourMainWindow";
/// The Run value that starts the listener at login.
const VALUE: &str = "Scour key";

/// `--keys`: hold the key until told to leave.
pub fn run() {
    scour_hotkey::listen(raise_or_start);
}

fn raise_or_start() {
    if raise() {
        return;
    }
    // SAFETY: lets the window about to start come to the front; no pointers.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    if let Ok(me) = std::env::current_exe() {
        let mut c = Command::new(&me);
        if let Some(dir) = me.parent() {
            c.current_dir(dir);
        }
        let _ = c.spawn();
    }
}

/// The open window brought forward, if there is one. True when it was.
pub fn raise() -> bool {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the `isize` below, alive for the whole walk.
        unsafe {
            if !GetPropW(hwnd, &HSTRING::from(MARK)).0.is_null() {
                *(found.0 as *mut isize) = hwnd.0 as isize;
                return FALSE;
            }
        }
        TRUE
    }
    let mut found: isize = 0;
    // SAFETY: the callback writes only `found`, which outlives the walk.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut isize as isize));
    }
    if found == 0 {
        return false;
    }
    let hwnd = HWND(found as *mut c_void);
    // SAFETY: a window handle just found; a stale one makes these fail, no more.
    unsafe {
        let _ = ShowWindow(
            hwnd,
            if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

/// Mark this window as the one. False while it has no native window yet:
/// the event loop's first turn comes before winit makes it.
pub fn mark(w: &slint::Window) -> bool {
    use i_slint_backend_winit::WinitWindowAccessor;
    use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    w.with_winit_window(|ww| {
        let Ok(handle) = ww.window_handle() else {
            return false;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return false;
        };
        let hwnd = HWND(h.hwnd.get() as *mut c_void);
        // SAFETY: this process's own window, which outlives the property.
        unsafe {
            SetPropW(
                hwnd,
                &HSTRING::from(MARK),
                Some(HANDLE(std::ptr::dangling_mut::<c_void>())),
            )
            .is_ok()
        }
    })
    .unwrap_or(false)
}

/// Mark the window as soon as it has a native one: tried every 100 ms, for
/// ten seconds at most, and no more once it took. The timer is returned to
/// be kept alive as long as the window.
pub fn mark_when_shown(w: &crate::MainWindow) -> std::rc::Rc<slint::Timer> {
    use slint::ComponentHandle;
    let timer = std::rc::Rc::new(slint::Timer::default());
    let weak = w.as_weak();
    let held = std::rc::Rc::downgrade(&timer);
    let tries = std::cell::Cell::new(0u32);
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(100),
        move || {
            tries.set(tries.get() + 1);
            let done = weak.upgrade().is_none_or(|w| mark(w.window())) || tries.get() >= 100;
            if done && let Some(t) = held.upgrade() {
                t.stop();
            }
        },
    );
    timer
}

/// The listener started at login from this program, and now if none is
/// running: a copy installed before it existed gets it the first time its
/// window opens. On a thread of its own: it starts `reg.exe`.
pub fn ensure_listener() {
    std::thread::spawn(|| {
        let Ok(me) = std::env::current_exe() else {
            return;
        };
        let command = format!("\"{}\" --keys", me.display());
        let _ = crate::autostart::reg(&[
            "add",
            crate::autostart::RUN_KEY,
            "/v",
            VALUE,
            "/t",
            "REG_SZ",
            "/d",
            &command,
            "/f",
        ]);
        if !scour_hotkey::listening() {
            let mut c = Command::new(&me);
            c.arg("--keys");
            if let Some(dir) = me.parent() {
                c.current_dir(dir);
            }
            let _ = c.spawn();
        }
    });
}

/// The listener stopped and kept from starting at login: an uninstall.
pub fn remove_listener() {
    scour_hotkey::stop_listening();
    let _ = crate::autostart::reg(&["delete", crate::autostart::RUN_KEY, "/v", VALUE, "/f"]);
}
