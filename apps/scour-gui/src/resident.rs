//! A Mac: Scour's window stays running once opened, as a Mac program does —
//! closing it hides it — and holds the key that opens it. Carbon tells only a
//! running application of a press: the service, which stays too, registers
//! a key and is never told. Started at login with `--background` (see
//! `autostart`), the window waits out of sight from then on, so the key
//! opens it at once.
//!
//! In the Dock and under ⌘⇥ while there is a window, and in neither once it
//! is closed: what is left then is the key. Hidden with ⌘H or put in the Dock
//! it stays there, since that is where it is looked for.
//!
//! One window holds the key: the one a plain start opens. A window told of
//! another service — a build being tried, beside the Scour in use — leaves it
//! alone and ends when it is closed ([`is_the_one`]).

use std::cell::RefCell;
use std::path::Path;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDidBecomeActiveNotification,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject,
    NSOperationQueue,
};
use slint::ComponentHandle;

use crate::MainWindow;

thread_local! {
    static WINDOW: RefCell<Option<slint::Weak<MainWindow>>> = const { RefCell::new(None) };
}

/// Whether a window asked to talk to `asked` is the one this account's key
/// opens: it was told nothing, or told the socket it would ask anyway. As the
/// path is written, not where it leads: that is what a window claims
/// (`start::only_one`), so a link to the service's socket is a second window
/// beside the first, and Carbon tells every program that registered a key of
/// a press — both would open.
pub fn is_the_one(asked: Option<&str>, own: &str) -> bool {
    asked.is_none_or(|asked| Path::new(asked) == Path::new(own))
}

/// Show when Scour is brought forward — from the Dock, Finder or ⌘⇥ — and,
/// for `the_one` ([`is_the_one`]), hold the key and hide on closing. `quiet`:
/// started out of sight, at login. The timer that keeps the key current is
/// returned, to live as long as the window.
pub fn keep(w: &MainWindow, quiet: bool, the_one: bool) -> slint::Timer {
    WINDOW.with(|cell| *cell.borrow_mut() = Some(w.as_weak()));
    if quiet {
        in_the_dock(false);
    }
    // Closed, the window goes and the keyboard goes back to the program that
    // was in front before it. One with no key has nothing to come back by, and
    // would run on unseen: it ends.
    w.window().on_close_requested(move || {
        if the_one {
            hide();
        } else {
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
    on_brought_forward(quiet.then(Instant::now));
    // Once AppKit has put its own handlers in place, which it does as it starts.
    let _ = slint::invoke_from_event_loop(on_opened_again);
    let timer = slint::Timer::default();
    if the_one && let Some(file) = scour_hotkey::Hotkey::detect().tools().kept.clone() {
        let held = RefCell::new(scour_hotkey::Held::default());
        held.borrow_mut().hold(&file, pressed);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || held.borrow_mut().hold(&file, pressed),
        );
    }
    timer
}

/// After Carbon's handler has returned: a window shown inside it would be
/// shown in the middle of an event AppKit is still handing out.
fn pressed() {
    // One line a press: a key that does nothing is otherwise a silence
    // nobody can tell from a key never pressed.
    eprintln!("scour-gui: the key was pressed");
    let _ = slint::invoke_from_event_loop(|| {
        if let Some(w) = window() {
            crate::start::present(&w);
        }
    });
}

pub(crate) fn window() -> Option<MainWindow> {
    WINDOW.with(|cell| cell.borrow().as_ref().and_then(slint::Weak::upgrade))
}

pub(crate) fn with_view<T>(
    w: &MainWindow,
    f: impl FnOnce(&objc2_app_kit::NSView) -> T,
) -> Option<T> {
    use i_slint_backend_winit::WinitWindowAccessor;
    use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use objc2_app_kit::NSView;

    MainThreadMarker::new()?;
    w.window().with_winit_window(|native| {
        let handle = native.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        // SAFETY: the main thread borrows winit's NSView only while the handle lives.
        let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        Some(f(view))
    })?
}

/// AppKit positions its traffic lights in points, independent of Scour's zoom.
pub fn measure_title(w: &MainWindow) {
    use objc2_app_kit::NSWindowButton;

    if !w.get_unified_title() {
        return;
    }
    with_view(w, |view| {
        let Some(win) = view.window() else { return };
        let Some(button) = win.standardWindowButton(NSWindowButton::ZoomButton) else {
            return;
        };
        let rect = button.convertRect_toView(button.bounds(), Some(view));
        let right = (rect.origin.x + rect.size.width) as f32;
        if right > 0.0 && rect.size.width > 0.0 {
            crate::trace(&format!("native window controls end at {right}pt"));
            w.set_controls_end(right);
        }
    });
}

/// A double press on the title bar does what the person chose in System
/// Settings (Desktop & Dock, "Double-click a window's title bar to"): zoom,
/// minimise, or nothing. Zoom when nothing was ever chosen, as AppKit does.
pub fn title_double_clicked(w: &MainWindow) {
    use objc2_foundation::{NSString, NSUserDefaults};

    with_view(w, |view| {
        let Some(win) = view.window() else { return };
        let defaults = NSUserDefaults::standardUserDefaults();
        let action = defaults
            .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
            .map(|s| s.to_string());
        // Before the menu had three choices, a switch said "minimise".
        let minimise = defaults.boolForKey(&NSString::from_str("AppleMiniaturizeOnDoubleClick"));
        match action.as_deref() {
            Some("None") => {}
            Some("Minimize") => win.performMiniaturize(None),
            None if minimise => win.performMiniaturize(None),
            _ => win.performZoom(None),
        }
    });
}

/// Scour out of hiding and in front, as a press of its key asks.
pub fn bring_forward() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    in_the_dock(true);
    app.unhide(None);
    // Deprecated for a cooperative `activate`, which is what it now does;
    // the newer call is not there on the Macs before 14.
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

fn hide() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).hide(None);
        in_the_dock(false);
    }
}

/// A program with a place in the Dock, a menu bar and a line under ⌘⇥, or one
/// with none of them.
fn in_the_dock(there: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let wanted = if there {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    };
    if app.activationPolicy() != wanted {
        app.setActivationPolicy(wanted);
    }
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass, and this one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScourOpenedAgain"]
    struct OpenedAgain;

    impl OpenedAgain {
        #[unsafe(method(opened:reply:))]
        fn opened(&self, _: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            let _ = slint::invoke_from_event_loop(|| {
                if let Some(w) = window() {
                    crate::start::present(&w);
                }
            });
        }
    }
);

/// Opened from Finder, Spotlight or the Dock while it runs: a Mac starts no
/// second program, it sends the one there is `rapp` — and puts it back in the
/// Dock, whether or not it is made frontmost.
fn on_opened_again() {
    const CORE: u32 = u32::from_be_bytes(*b"aevt");
    const REOPEN: u32 = u32::from_be_bytes(*b"rapp");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: the plain initialiser; the handler has the two arguments the
    // manager calls it with, and is kept for the life of the process, which
    // the manager does not do.
    unsafe {
        let handler: Retained<OpenedAgain> = msg_send![OpenedAgain::alloc(mtm), init];
        let () = msg_send![
            &*NSAppleEventManager::sharedAppleEventManager(),
            setEventHandler: &*handler,
            andSelector: sel!(opened:reply:),
            forEventClass: CORE,
            andEventID: REOPEN,
        ];
        std::mem::forget(handler);
    }
}

/// Scour made the frontmost program while its window is hidden — under ⌘⇥, or
/// by its Dock icon — shows the window. `quiet_since`: a window started
/// out of sight that is made frontmost as it starts hands the keyboard back.
fn on_brought_forward(quiet_since: Option<Instant>) {
    let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
        let starting = quiet_since.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let _ = slint::invoke_from_event_loop(move || {
            if starting {
                hide();
                return;
            }
            if let Some(w) = window()
                && !w.window().is_visible()
            {
                crate::start::present(&w);
            }
        });
    });
    // SAFETY: the block runs on the main queue, the thread the window and
    // `WINDOW` belong to; the observer is kept for the life of the process.
    unsafe {
        let observer = NSNotificationCenter::defaultCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidBecomeActiveNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            );
        std::mem::forget(observer);
    }
}

#[cfg(test)]
mod tests {
    use super::is_the_one;

    /// A preview was left running on a link to the service's own socket, and
    /// the key opened two windows.
    #[test]
    fn only_the_window_of_the_accounts_own_socket_takes_the_key() {
        let own = "/Users/x/Library/Application Support/scour/scour.sock";
        assert!(is_the_one(None, own));
        assert!(is_the_one(Some(own), own));
        assert!(is_the_one(
            Some("/Users/x/Library/Application Support//scour/scour.sock"),
            own
        ));
        assert!(!is_the_one(Some("/tmp/scour-preview/service"), own));
        assert!(!is_the_one(Some(""), own));
    }
}
