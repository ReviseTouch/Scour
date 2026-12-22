//! The theme chosen in the settings, put on.
//!
//! [`Theme`] colours what Scour draws. The title bar and Slint's own widgets
//! go by the desktop's theme instead: on a dark Mac with Scour light, the
//! scrollbar of the settings was white at 8% on white, and nobody saw it. On a
//! Mac the choice is therefore the program's own appearance too, and both
//! follow it.

use slint::ComponentHandle;

use crate::{MainWindow, Theme};

/// `light` or `dark`; anything else follows the desktop.
pub fn wear(w: &MainWindow, theme: &str) {
    w.global::<Theme>().set_chosen(theme.into());
    #[cfg(target_os = "macos")]
    wear_natively(theme);
}

/// The program's rather than the window's: winit says nothing of a theme given
/// to a window, so Slint would keep the old one until the window is next shown.
#[cfg(target_os = "macos")]
fn wear_natively(theme: &str) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    };

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: AppKit's own constants, there for the life of the process.
    let name = match theme {
        "light" => Some(unsafe { NSAppearanceNameAqua }),
        "dark" => Some(unsafe { NSAppearanceNameDarkAqua }),
        _ => None,
    };
    let worn = name.and_then(NSAppearance::appearanceNamed);
    NSApplication::sharedApplication(mtm).setAppearance(worn.as_deref());
}
