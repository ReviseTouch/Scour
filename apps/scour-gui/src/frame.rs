//! A press let go of on the window's frame.
//!
//! On GNOME, winit draws the title bar and the resize edges itself, as
//! subsurfaces of the window. A press that starts in the window and is let go
//! of on one of them — the scrollbar's thumb dragged a pixel past the right
//! edge — has its release handed to the frame, and Slint is told only that the
//! pointer left. The thumb then stays held: every return of the pointer drags
//! the list until the next click. Measured with `WAYLAND_DEBUG=client`: the
//! button went down on the window's surface, the pointer entered the right
//! edge's surface at x 1.6, and the button came up there.
//!
//! Under the press the compositor keeps the pointer on this client, so on
//! Wayland the pointer leaving while the button is down means it went onto
//! the frame. The press is let go of then, at the last place Slint saw.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use i_slint_backend_winit::winit::event::{ElementState, MouseButton, WindowEvent};
use i_slint_backend_winit::{EventResult, WinitWindowAccessor};

type RightPress = Box<dyn Fn(slint::LogicalPosition) -> bool>;
type KeyWatch = Box<dyn Fn(&WindowEvent)>;

thread_local! {
    /// Who takes a right press before Slint does, and says whether it did.
    static RIGHT: RefCell<Option<RightPress>> = const { RefCell::new(None) };
    /// Who watches the modifiers go down and up, and the window's focus.
    static KEYS: RefCell<Option<KeyWatch>> = const { RefCell::new(None) };
}

/// Take a right press, at its place, before the item under it can: a
/// drawing's text takes every press for itself, and the preview's menu would
/// never open over it. `taken` says whether the press was its.
pub fn on_right_press(taken: impl Fn(slint::LogicalPosition) -> bool + 'static) {
    RIGHT.with(|r| *r.borrow_mut() = Some(Box::new(taken)));
}

/// Be told of the modifiers, the presses and a lost focus before Slint is:
/// what Ctrl or Alt held alone is, whatever has the focus.
pub fn on_key_event(watch: impl Fn(&WindowEvent) + 'static) {
    KEYS.with(|k| *k.borrow_mut() = Some(Box::new(watch)));
}

/// A right press here: whether it was taken. A synthetic press asks too.
pub fn right_press(at: slint::LogicalPosition) -> bool {
    RIGHT.with(|r| r.borrow().as_ref().is_some_and(|f| f(at)))
}

/// Attach once. The frame's part is a no-op off Wayland, where the release
/// is not lost; the right press and focus wake are everywhere's.
pub fn let_go_on_the_frame(window: &crate::MainWindow, on_wake: impl Fn() + 'static) {
    use slint::ComponentHandle;
    let w = window.window();
    #[cfg(target_os = "macos")]
    let weak = window.as_weak();
    // Asked at the first event rather than here: the winit window may not
    // exist yet when this is attached.
    let wayland: Cell<Option<bool>> = Cell::new(None);
    let held = Rc::new(Cell::new(false));
    let at = Rc::new(Cell::new(slint::LogicalPosition::default()));
    w.on_winit_window_event(move |w, event| {
        #[cfg(target_os = "macos")]
        if let WindowEvent::Focused(active) = event
            && let Some(window) = weak.upgrade()
        {
            window.set_key_window(*active);
        }
        #[cfg(target_os = "macos")]
        if matches!(event, WindowEvent::Focused(true) | WindowEvent::Resized(_))
            && let Some(window) = weak.upgrade()
        {
            crate::resident::measure_title(&window);
        }
        if matches!(
            event,
            WindowEvent::ModifiersChanged(_)
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Focused(false)
        ) {
            KEYS.with(|k| {
                if let Some(watch) = k.borrow().as_ref() {
                    watch(event);
                }
            });
        }
        if matches!(
            event,
            WindowEvent::Focused(true)
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                }
        ) {
            on_wake();
        }
        // Windows' own motion preference is read again on focus, after this
        // filter; less motion is asked for once Slint has done that.
        #[cfg(windows)]
        if matches!(event, WindowEvent::Focused(true)) {
            slint::Timer::single_shot(std::time::Duration::ZERO, crate::start::still_motion);
        }
        if let WindowEvent::CursorMoved { position, .. } = event {
            at.set(slint::LogicalPosition::from_physical(
                slint::PhysicalPosition::new(position.x as i32, position.y as i32),
                w.scale_factor(),
            ));
        }
        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            button: MouseButton::Right,
            ..
        } = event
            && right_press(at.get())
        {
            return EventResult::PreventDefault;
        }
        let on = wayland.get().unwrap_or_else(|| {
            let on = on_wayland(w);
            wayland.set(Some(on));
            on
        });
        if !on {
            return EventResult::Propagate;
        }
        match event {
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => held.set(*state == ElementState::Pressed),
            WindowEvent::CursorLeft { .. } if held.get() => {
                held.set(false);
                crate::trace("frame: a press left for the frame, let go");
                w.dispatch_event(slint::platform::WindowEvent::PointerReleased {
                    position: at.get(),
                    button: slint::platform::PointerEventButton::Left,
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn on_wayland(w: &slint::Window) -> bool {
    use i_slint_backend_winit::winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    w.with_winit_window(|ww| {
        matches!(
            ww.display_handle().map(|d| d.as_raw()),
            Ok(RawDisplayHandle::Wayland(_))
        )
    })
    .unwrap_or(false)
}
