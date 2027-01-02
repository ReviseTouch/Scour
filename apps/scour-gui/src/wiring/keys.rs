//! The keys somebody moved. `scour_ui::shortcuts` decides what a key is
//! called, which line it belongs to and whether it may move; this keeps the
//! window's map, answers the query's key handler from it, and draws the
//! screen of keys where they are moved.

use super::*;
use scour_ui::faces::Face;
use scour_ui::shortcuts::{self, Custom};
use std::cell::Cell;

/// The text of a press that stands for a line of the table and not for a key:
/// of Slint's private characters, and no key's ([`name`] passes them over).
const ASKED: &str = "\u{F8FE}";

thread_local! {
    /// The line an [`ASKED`] press stands for.
    static LINE: Cell<&'static str> = const { Cell::new("") };
    /// The window's moved keys, as the service keeps them under `window`.
    static CUSTOM: RefCell<Custom> = const { RefCell::new(Custom::new()) };
    /// The last thing the screen said about a move, and whether it was a no.
    static TOLD: RefCell<(String, bool)> = const { RefCell::new((String::new(), false)) };
}

/// A key's name from what Slint hands the key handler: its own private
/// characters for the keys with no text, the text otherwise. `None` for a
/// key that is only a modifier, which a press waits past.
pub(crate) fn name(text: &str) -> Option<String> {
    use slint::platform::Key;
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let named: &[(Key, &str)] = &[
        (Key::F1, "F1"),
        (Key::F2, "F2"),
        (Key::F3, "F3"),
        (Key::F4, "F4"),
        (Key::F5, "F5"),
        (Key::F6, "F6"),
        (Key::F7, "F7"),
        (Key::F8, "F8"),
        (Key::F9, "F9"),
        (Key::F10, "F10"),
        (Key::F11, "F11"),
        (Key::F12, "F12"),
        (Key::Delete, "Delete"),
        (Key::Insert, "Insert"),
        (Key::Backspace, "Backspace"),
        (Key::Return, "Enter"),
        (Key::Escape, "Esc"),
        (Key::Tab, "Tab"),
        (Key::Backtab, "Tab"),
        (Key::Home, "Home"),
        (Key::End, "End"),
        (Key::PageUp, "PgUp"),
        (Key::PageDown, "PgDn"),
        (Key::UpArrow, "↑"),
        (Key::DownArrow, "↓"),
        (Key::LeftArrow, "←"),
        (Key::RightArrow, "→"),
        (Key::Menu, "Menu"),
    ];
    if let Some((_, n)) = named.iter().find(|(k, _)| char::from(*k) == c) {
        return Some((*n).to_string());
    }
    let modifiers = [
        Key::Shift,
        Key::ShiftR,
        Key::Control,
        Key::ControlR,
        Key::Alt,
        Key::AltGr,
        Key::Meta,
        Key::MetaR,
        Key::CapsLock,
    ];
    if modifiers.iter().any(|k| char::from(*k) == c) || c.is_control() {
        return None;
    }
    // Slint's other private characters are keys nobody can be given.
    if ('\u{F700}'..='\u{F8FF}').contains(&c) {
        return None;
    }
    Some(if c == ' ' {
        "Space".into()
    } else {
        c.to_string()
    })
}

/// The key as the table writes it, from one press.
fn chord_of(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    name(text).map(|key| shortcuts::chord(ctrl, alt, shift, &key))
}

/// Which line a press is, which the query's key handler asks first.
pub(crate) fn act_of(
    text: slint::SharedString,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> slint::SharedString {
    if text == ASKED {
        return LINE.get().into();
    }
    chord_of(&text, ctrl, alt, shift)
        .and_then(|chord| CUSTOM.with(|c| shortcuts::action(Face::Window, &c.borrow(), &chord)))
        .unwrap_or("")
        .into()
}

/// Do a line of the table as a press of its key does it, whatever its key is
/// now, or with none. Ctrl is held through it, or the field takes the press
/// for a character typed.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn ask(w: &MainWindow, line: &'static str) {
    LINE.set(line);
    w.invoke_focus_query();
    pressed(w, &[slint::platform::Key::Control], ASKED);
}

/// A key that types, as the table writes it, pressed and let go in the field
/// in use.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn press(w: &MainWindow, chord: &str) {
    use slint::platform::Key;
    let (ctrl, alt, shift, key) = shortcuts::held_of(chord);
    let held: Vec<Key> = [(ctrl, Key::Control), (alt, Key::Alt), (shift, Key::Shift)]
        .into_iter()
        .filter_map(|(is, key)| is.then_some(key))
        .collect();
    pressed(w, &held, &key.to_lowercase());
}

#[cfg(any(test, target_os = "macos"))]
fn pressed(w: &MainWindow, held: &[slint::platform::Key], text: &str) {
    use slint::platform::WindowEvent;
    let window = w.window();
    for key in held {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: (*key).into(),
        });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: text.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: text.into() });
    for key in held.iter().rev() {
        window.dispatch_event(WindowEvent::KeyReleased {
            text: (*key).into(),
        });
    }
}

/// The window's moved keys, as they stand.
pub(crate) fn custom() -> Custom {
    CUSTOM.with(|c| c.borrow().clone())
}

/// What a menu item prints beside itself in this window, as the window shows
/// keys.
pub(crate) fn menu_key(id: &str, printed: &'static str) -> String {
    shortcuts::shown(&CUSTOM.with(|c| shortcuts::menu_key(Face::Window, &c.borrow(), id, printed)))
}

/// The screen of keys, as it stands, in the catalogue's words.
pub(crate) fn draw(w: &MainWindow, cat: &Catalogue) {
    let rows = CUSTOM.with(|c| shortcuts::lines(Face::Window, &c.borrow()));
    let moved = rows.iter().any(|r| r.changed);
    let lines: Vec<KeyLine> = rows
        .into_iter()
        .map(|r| KeyLine {
            heading: if r.heading.is_empty() {
                slint::SharedString::new()
            } else {
                t(cat, r.heading)
            },
            id: r.id.into(),
            keys: shortcuts::shown(&r.keys).into(),
            what: t(cat, r.msgid),
            fixed: r.fixed,
            changed: r.changed,
        })
        .collect();
    w.set_key_lines(ModelRc::new(VecModel::from(lines)));
    w.set_keys_moved(moved);
    w.set_tab_new_key(menu_key("tab-new", "").into());
    w.set_keys_said(t(cat, "Shortcuts"));
    w.set_keys_note(t(
        cat,
        "Click a key to give that line another. Esc leaves it as it was.",
    ));
    w.set_keys_wait(t(cat, "press the key…"));
    w.set_keys_none(t(cat, "no key"));
    w.set_keys_back(t(cat, "Put it back"));
    w.set_keys_back_all(t(cat, "Put every key back"));
    TOLD.with(|told| {
        let (said, bad) = &*told.borrow();
        w.set_keys_told(said.as_str().into());
        w.set_keys_told_bad(*bad);
    });
    #[cfg(target_os = "macos")]
    crate::menubar::draw(cat);
}

/// Keep the window's map with the service, whole: the change replaces this
/// face's and leaves the page's alone.
fn save(link: &Link) {
    let keys = CUSTOM.with(|c| c.borrow().clone());
    link.send(Ask::Remember {
        change: scour_settings::Change {
            keys: [("window".to_string(), keys)].into(),
            ..Default::default()
        },
    });
}

pub(crate) fn wire(wiring: &Wiring) {
    let Wiring {
        window,
        kept,
        cat,
        link,
        ..
    } = *wiring;
    CUSTOM.with(|c| *c.borrow_mut() = kept.keys.get("window").cloned().unwrap_or_default());
    draw(window, &cat.borrow());

    window.on_key_act(act_of);
    window.on_key_tip(|id, held| {
        shortcuts::shown(&CUSTOM.with(|c| shortcuts::tip(Face::Window, &c.borrow(), &id, &held)))
            .into()
    });
    watch_held(window);
    // A press on the screen of keys, for the line waiting for one. True when
    // it is settled, either way; a modifier alone keeps it waiting.
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        let link = Rc::clone(link);
        window.on_key_capture(move |id, text, ctrl, alt, shift| {
            let Some(w) = weak.upgrade() else {
                return true;
            };
            let Some(chord) = chord_of(&text, ctrl, alt, shift) else {
                return false;
            };
            let cat = cat.borrow().clone();
            let said = CUSTOM.with(|c| {
                let mut c = c.borrow_mut();
                shortcuts::bind(Face::Window, &mut c, &id, &chord)
            });
            let shown = shortcuts::shown(&chord);
            let told = match said {
                Err(why) => (format!("{shown}: {}", t(&cat, why)), true),
                Ok(Some(other)) => (
                    t(&cat, "{key} was “{what}”; that line has it no more")
                        .replace("{key}", &shown)
                        .replace("{what}", &t(&cat, other.msgid)),
                    false,
                ),
                Ok(None) => (String::new(), false),
            };
            let moved = !told.1;
            TOLD.with(|t| *t.borrow_mut() = told);
            if moved {
                save(&link);
            }
            draw(&w, &cat);
            true
        });
    }
    // Back to the table: one line, or with no id every one.
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        let link = Rc::clone(link);
        window.on_key_reset(move |id| {
            let Some(w) = weak.upgrade() else { return };
            CUSTOM.with(|c| {
                let mut c = c.borrow_mut();
                if id.is_empty() {
                    c.clear();
                } else {
                    shortcuts::reset(&mut c, &id);
                }
            });
            TOLD.with(|t| *t.borrow_mut() = (String::new(), false));
            save(&link);
            draw(&w, &cat.borrow());
        });
    }
}

/// Ctrl or Alt held alone for a moment puts the keys over what they open. A
/// press of anything else with it puts them away until it is let go: a chord
/// typed at speed never shows them. A lost focus puts them away too, as the
/// release then goes to another window. On a Mac the window's Ctrl is ⌘.
fn watch_held(window: &MainWindow) {
    use i_slint_backend_winit::winit::event::{ElementState, WindowEvent};
    use i_slint_backend_winit::winit::keyboard::{Key, NamedKey};
    let weak = window.as_weak();
    let timer = slint::Timer::default();
    let pending: std::cell::Cell<&'static str> = std::cell::Cell::new("");
    let spent = std::cell::Cell::new(false);
    crate::frame::on_key_event(move |event| {
        let Some(w) = weak.upgrade() else { return };
        let put_away = || {
            timer.stop();
            pending.set("");
            if !w.get_key_held().is_empty() {
                w.set_key_held(slint::SharedString::new());
            }
        };
        match event {
            WindowEvent::ModifiersChanged(m) => {
                let m = m.state();
                let (ctrl, other) = if shortcuts::ON_MAC {
                    (m.super_key(), m.control_key())
                } else {
                    (m.control_key(), m.super_key())
                };
                let held = match (ctrl, m.alt_key(), other) {
                    (true, false, false) => "ctrl",
                    (false, true, false) => "alt",
                    _ => "",
                };
                if held.is_empty() {
                    spent.set(false);
                    put_away();
                } else if !spent.get() && pending.get() != held {
                    put_away();
                    pending.set(held);
                    let weak = weak.clone();
                    timer.start(
                        slint::TimerMode::SingleShot,
                        std::time::Duration::from_millis(HOLD_MS),
                        move || {
                            if let Some(w) = weak.upgrade() {
                                w.set_key_held(held.into());
                            }
                        },
                    );
                }
            }
            WindowEvent::KeyboardInput { event: k, .. }
                if k.state == ElementState::Pressed
                    && !matches!(
                        k.logical_key,
                        Key::Named(
                            NamedKey::Control
                                | NamedKey::Alt
                                | NamedKey::AltGraph
                                | NamedKey::Shift
                                | NamedKey::Super
                                | NamedKey::Meta
                        )
                    ) =>
            {
                if !pending.get().is_empty() {
                    spent.set(true);
                }
                put_away();
            }
            WindowEvent::Focused(false) => {
                spent.set(false);
                put_away();
            }
            _ => {}
        }
    });
}

/// How long Ctrl or Alt is held before the keys show.
const HOLD_MS: u64 = 400;

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::Key;

    fn text(k: Key) -> String {
        char::from(k).to_string()
    }

    #[test]
    fn a_press_is_named_as_the_table_names_it() {
        assert_eq!(chord_of("h", true, false, false).as_deref(), Some("Ctrl+H"));
        assert_eq!(
            chord_of("C", true, false, true).as_deref(),
            Some("Ctrl+Shift+C")
        );
        assert_eq!(
            chord_of(&text(Key::F1), false, false, false).as_deref(),
            Some("F1")
        );
        assert_eq!(
            chord_of(&text(Key::DownArrow), false, true, false).as_deref(),
            Some("Alt+↓")
        );
        assert_eq!(
            chord_of(&text(Key::Backtab), true, false, true).as_deref(),
            Some("Ctrl+Shift+Tab")
        );
        assert_eq!(
            chord_of(" ", true, false, false).as_deref(),
            Some("Ctrl+Space")
        );
        assert_eq!(chord_of("/", true, false, true).as_deref(), Some("Ctrl+/"));
        assert_eq!(chord_of(&text(Key::Control), true, false, false), None);
        assert_eq!(chord_of(&text(Key::Shift), false, false, true), None);
    }

    /// Every key the table gives the window is one a press can name, or the
    /// line would show a key that never arrives.
    #[test]
    fn every_key_the_window_is_given_can_be_pressed() {
        let pressable: Vec<String> = (0x20u8..0x7f)
            .map(|b| (b as char).to_string())
            .chain(
                [
                    Key::F1,
                    Key::F2,
                    Key::F3,
                    Key::F6,
                    Key::F10,
                    Key::F11,
                    Key::Delete,
                    Key::Backspace,
                    Key::Return,
                    Key::Tab,
                    Key::PageUp,
                    Key::PageDown,
                    Key::LeftArrow,
                    Key::RightArrow,
                    Key::DownArrow,
                    Key::UpArrow,
                    Key::Menu,
                ]
                .map(text),
            )
            .collect();
        let mac = |s: &shortcuts::Shortcut| s.keys_on(Face::Window, true);
        for s in shortcuts::KEYS.iter().filter(|s| !s.fixed) {
            for k in shortcuts::alternatives(s.window).chain(shortcuts::alternatives(mac(s))) {
                let found = pressable.iter().any(|p| {
                    [false, true].iter().any(|&ctrl| {
                        [false, true].iter().any(|&alt| {
                            [false, true]
                                .iter()
                                .any(|&shift| chord_of(p, ctrl, alt, shift).as_deref() == Some(k))
                        })
                    })
                });
                assert!(found, "{k} cannot be pressed");
            }
        }
    }
}
