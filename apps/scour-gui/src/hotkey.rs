//! The desktop's key that opens Scour, as the window shows it. Every
//! `scour-hotkey` call spawns a process, so each runs on a thread of its own
//! and comes back as [`Got::Key`]; what the row says about a state is a
//! function of that state alone — [`shown`], [`costs`], [`nudge`].

use std::cell::RefCell;
use std::rc::Rc;

use scour_core::Catalog;
use scour_hotkey::{Applies, Error, Hotkey, Key, KeyError, Modifier, Status};
use scour_i18n::Catalogue;
use scour_ui::faces::Face;
use scour_ui::shortcuts;
use slint::ComponentHandle;

use crate::link::{Ask, Got, Link};
use crate::{MainWindow, t};

/// What the first-run line offers, in the neutral spelling.
pub const OFFERED: &str = "super+f";

/// What a worker was asked to do.
pub enum Deed {
    Look,
    /// `nudge` is true when the first-run line asked, so a failure is shown
    /// where that line was rather than in the panel nobody has opened.
    Bind {
        key: Key,
        nudge: bool,
    },
    Clear,
}

/// What it found. Plain data: it crosses a thread.
#[derive(Debug)]
pub enum Done {
    Looked {
        status: Result<Status, Error>,
        can_bind: bool,
        /// The desktop's other keys that already open Scour, by name.
        others: Vec<(String, Key)>,
    },
    Bound {
        outcome: Result<Applies, Error>,
        nudge: bool,
    },
    Cleared(Result<(), Error>),
}

/// What the window knows about the key between answers.
#[derive(Default)]
struct Desk {
    /// `None` until the first worker has answered.
    status: Option<Result<Status, Error>>,
    can_bind: bool,
    /// `Settings::key_hint_seen`: some face has already offered this.
    seen: bool,
    /// A binding written on KDE, which is not in force until the next login.
    later: bool,
    /// The line under the field: a key refused, or why an action failed.
    error: String,
    /// What the key pressed would cost, a line each; empty when nothing.
    warn: String,
    /// The key pressed in the field, which "Bind" writes.
    captured: Option<Key>,
    others: Vec<(String, Key)>,
    /// Why the first-run bind failed. The strip stays to say it.
    nudge_error: String,
}

thread_local! {
    /// The UI thread's own copy. Nothing else ever reads it.
    static DESK: RefCell<Desk> = RefCell::new(Desk::default());
}

/// Ask the desktop, off the UI thread; the answer arrives as [`Got::Key`].
pub fn work(deed: Deed) {
    std::thread::spawn(move || {
        let hk = Hotkey::detect();
        let done = match deed {
            Deed::Look => Done::Looked {
                status: hk.status(),
                can_bind: hk.can_bind(),
                others: hk.others(),
            },
            Deed::Bind { key, nudge } => Done::Bound {
                outcome: hk.bind(&key),
                nudge,
            },
            Deed::Clear => Done::Cleared(hk.clear()),
        };
        let _ = slint::invoke_from_event_loop(move || crate::deliver(Got::Key(Box::new(done))));
    });
}

/// Read the desktop once, at start-up. `seen` is what the settings say.
pub fn start(seen: bool) {
    DESK.with(|d| d.borrow_mut().seen = seen);
    work(Deed::Look);
}

/// The strings that do not depend on the state, and then the ones that do.
pub fn words(w: &MainWindow, cat: &Catalogue) {
    w.set_key_title(t(cat, "Keyboard shortcut"));
    w.set_key_copy(t(cat, "Copy"));
    w.set_key_remove(t(cat, "Remove"));
    w.set_key_hint(t(cat, shortcuts::GIVEN_CLICK));
    w.set_key_wait(t(cat, "press the key…"));
    w.set_key_wait_note(t(cat, shortcuts::GIVEN_UNSEEN));
    // On Windows the first-run line asks the other thing worth asking once:
    // nothing here can bind a key there, and a service that starts with the
    // system is what keeps the index current between windows. On a Mac the
    // key is bound already, and held by the window, which has to be running.
    if crate::service_mode::OFFERED {
        // The service first: it is the faster index and the one that never
        // misses a change. Starting with Windows is the way without rights.
        w.set_key_nudge_text(t(
            cat,
            "Faster indexing: run Scour as a Windows service? It asks once for administrator rights.",
        ));
        w.set_key_nudge_yes(t(cat, "Run as a service"));
        w.set_key_nudge_other(t(cat, "Only start with Windows"));
    } else if crate::autostart::OFFERED {
        w.set_key_nudge_text(t(
            cat,
            "Open Scour with its key from the moment you log in: start Scour at login?",
        ));
        w.set_key_nudge_yes(t(cat, "Start at login"));
    } else {
        w.set_key_nudge_text(t(cat, "Open Scour from anywhere: bind Super+F"));
        w.set_key_nudge_yes(t(cat, "Bind Super+F"));
    }
    w.set_key_nudge_no(t(cat, "Not now"));
    draw(w, cat);
}

/// An answer from a worker, on the UI thread.
pub fn landed(w: &MainWindow, cat: &Catalogue, done: Done) {
    let look_again = DESK.with(|d| {
        let mut d = d.borrow_mut();
        match done {
            Done::Looked {
                status,
                can_bind,
                others,
            } => {
                d.can_bind = can_bind;
                d.status = Some(status);
                d.others = others;
                false
            }
            Done::Bound {
                outcome: Ok(applies),
                ..
            } => {
                d.later = applies == Applies::AfterLogin;
                d.error.clear();
                d.warn.clear();
                d.captured = None;
                d.nudge_error.clear();
                true
            }
            Done::Bound {
                outcome: Err(e),
                nudge,
            } => {
                let sentence = why(cat, &e);
                if nudge {
                    d.nudge_error = sentence;
                } else {
                    d.error = sentence;
                }
                false
            }
            Done::Cleared(Ok(())) => {
                d.later = false;
                d.error.clear();
                d.warn.clear();
                d.captured = None;
                true
            }
            Done::Cleared(Err(e)) => {
                d.error = why(cat, &e);
                false
            }
        }
    });
    // What is in force is the desktop's answer, never what was just written.
    if look_again {
        w.set_key_typed(slint::SharedString::new());
        work(Deed::Look);
    }
    draw(w, cat);
}

/// The five presses the row and the first-run line make.
pub fn wire(w: &MainWindow, link: &Rc<Link>, cat: &Rc<RefCell<Rc<Catalogue>>>) {
    // The field takes a press, not text: the key as it was pressed, told
    // what it would cost before anything is written.
    {
        let weak = w.as_weak();
        let cat = Rc::clone(cat);
        w.on_key_captured(move |text, ctrl, alt, shift, sup| {
            let Some(w) = weak.upgrade() else {
                return true;
            };
            let Some(name) = crate::wiring::keys::name(&text) else {
                return false;
            };
            let cat = cat.borrow().clone();
            let custom = crate::wiring::keys::custom();
            let given = shortcuts::given(Face::Window, &custom, sup, ctrl, alt, shift, &name);
            // Slint hands a Mac's ⌘ over as Ctrl and its ⌃ as Super; the
            // desktop's key names them as macOS does.
            let (command, control) = if shortcuts::ON_MAC {
                (ctrl, sup)
            } else {
                (sup, ctrl)
            };
            let key = Key::parse(&spelling(command, control, alt, shift, &name));
            DESK.with(|d| {
                let mut d = d.borrow_mut();
                d.nudge_error.clear();
                d.error.clear();
                d.warn.clear();
                d.captured = None;
                match (key, given.refused) {
                    (_, Some(why)) => d.error = cat.get(why).into_owned(),
                    (Err(e), None) => d.error = spelt(&cat, &e),
                    (Ok(key), None) => {
                        d.warn = costs(&cat, &given, &label(&key));
                        d.captured = Some(key);
                    }
                }
            });
            draw(&w, &cat);
            true
        });
    }
    {
        let weak = w.as_weak();
        let cat = Rc::clone(cat);
        w.on_key_bind_pressed(move || {
            let Some(w) = weak.upgrade() else { return };
            let cat = cat.borrow().clone();
            match DESK.with(|d| d.borrow().captured.clone()) {
                Some(key) => work(Deed::Bind { key, nudge: false }),
                None => {
                    DESK.with(|d| d.borrow_mut().error = spelt(&cat, &KeyError::Empty));
                    draw(&w, &cat);
                }
            }
        });
    }
    w.on_key_remove_pressed(|| work(Deed::Clear));
    {
        let weak = w.as_weak();
        let cat = Rc::clone(cat);
        w.on_key_command_copied(move || {
            let Some(w) = weak.upgrade() else { return };
            let cat = cat.borrow().clone();
            let command = w.get_key_command().to_string();
            let said = match scour_clip::text(&command) {
                Ok(()) => String::new(),
                Err(e) => format!("{e}"),
            };
            DESK.with(|d| d.borrow_mut().error = said);
            draw(&w, &cat);
        });
    }
    {
        let weak = w.as_weak();
        let cat = Rc::clone(cat);
        let link = Rc::clone(link);
        w.on_key_nudged(move |yes| {
            let Some(w) = weak.upgrade() else { return };
            let cat = cat.borrow().clone();
            // Either answer settles it for every face, before anything is bound:
            // a line nobody wants must not come back because a bind failed.
            DESK.with(|d| {
                let mut d = d.borrow_mut();
                d.seen = true;
                d.nudge_error.clear();
            });
            link.send(Ask::Remember {
                change: scour_settings::Change {
                    key_hint_seen: Some(true),
                    ..Default::default()
                },
            });
            if yes && crate::service_mode::OFFERED {
                w.invoke_service_switch();
            } else if yes && crate::autostart::OFFERED {
                if let Err(e) = crate::autostart::set(true) {
                    DESK.with(|d| d.borrow_mut().nudge_error = e);
                }
                w.set_autostart_on(crate::autostart::is_on());
            } else if yes && let Ok(key) = Key::parse(OFFERED) {
                work(Deed::Bind { key, nudge: true });
            }
            draw(&w, &cat);
        });
    }
    // Windows' second yes: no service, only the session's scourd at login.
    {
        let weak = w.as_weak();
        let cat = Rc::clone(cat);
        let link = Rc::clone(link);
        w.on_key_nudged_other(move || {
            let Some(w) = weak.upgrade() else { return };
            let cat = cat.borrow().clone();
            DESK.with(|d| {
                let mut d = d.borrow_mut();
                d.seen = true;
                d.nudge_error.clear();
            });
            link.send(Ask::Remember {
                change: scour_settings::Change {
                    key_hint_seen: Some(true),
                    ..Default::default()
                },
            });
            if let Err(e) = crate::autostart::set(true) {
                DESK.with(|d| d.borrow_mut().nudge_error = e);
            }
            w.set_autostart_on(crate::autostart::is_on());
            draw(&w, &cat);
        });
    }
}

/// Write the row and the first-run line from what is known now.
fn draw(w: &MainWindow, cat: &Catalogue) {
    DESK.with(|d| {
        let d = d.borrow();
        let Shown {
            state,
            command,
            bound,
        } = shown(cat, d.status.as_ref());
        w.set_key_state(state.into());
        w.set_key_command(command.into());
        w.set_key_bound(bound);
        w.set_key_can_bind(d.can_bind);
        w.set_key_bind(t(cat, if bound { "Change" } else { "Bind" }));
        w.set_key_later(if d.later {
            t(cat, "It takes effect after the next login.")
        } else {
            slint::SharedString::new()
        });
        w.set_key_error(d.error.as_str().into());
        w.set_key_warn(d.warn.as_str().into());
        w.set_key_typed(d.captured.as_ref().map(label).unwrap_or_default().into());
        w.set_key_others(others(cat, &d.others).into());
        w.set_key_nudge(if crate::service_mode::OFFERED {
            // Asked already, in effect, when the service is what runs.
            !d.seen && !crate::service_mode::active()
        } else if crate::autostart::OFFERED {
            !d.seen && !crate::autostart::is_on()
        } else {
            nudge(d.status.as_ref(), d.can_bind, d.seen, !d.others.is_empty())
        });
        w.set_key_nudge_error(d.nudge_error.as_str().into());
    });
}

/// What the row says about the state, and the command to bind by hand.
pub struct Shown {
    pub state: String,
    /// Empty unless this program cannot write the binding itself.
    pub command: String,
    pub bound: bool,
}

/// The row's words for one state. `None` is "no worker has answered yet".
pub fn shown(cat: &Catalogue, status: Option<&Result<Status, Error>>) -> Shown {
    let plain = |state: String| Shown {
        state,
        command: String::new(),
        bound: false,
    };
    match status {
        None => plain(String::new()),
        Some(Ok(Status::Bound(key))) => Shown {
            state: label(key),
            command: String::new(),
            bound: true,
        },
        Some(Ok(Status::Unbound)) => plain(cat.get("not bound").into_owned()),
        Some(Ok(Status::CannotBind { command })) => Shown {
            state: cat
                .get("This desktop cannot be bound from here. Bind a key of your choice to:")
                .into_owned(),
            command: command.clone(),
            bound: false,
        },
        Some(Err(e)) => plain(why(cat, e)),
    }
}

/// The key as the table writes keys: `Super+F`, `Ctrl+Alt+S`.
pub fn label(key: &Key) -> String {
    let has = |m| key.modifiers().contains(&m);
    shortcuts::desktop_label(
        has(Modifier::Super),
        has(Modifier::Ctrl),
        has(Modifier::Alt),
        has(Modifier::Shift),
        key.key(),
    )
}

/// A press in the desktop key's spelling. A sign drops the Shift that made
/// it, as the table writes keys.
fn spelling(sup: bool, ctrl: bool, alt: bool, shift: bool, name: &str) -> String {
    let sign = name.chars().count() == 1 && !name.chars().all(char::is_alphabetic);
    let mut out = String::new();
    for (on, m) in [
        (sup, "super+"),
        (ctrl, "ctrl+"),
        (alt, "alt+"),
        (shift && !sign, "shift+"),
    ] {
        if on {
            out.push_str(m);
        }
    }
    out.push_str(shortcuts::to_desktop(name));
    out
}

/// What a key would cost as the one that opens Scour, a line each.
pub fn costs(cat: &Catalogue, given: &shortcuts::Given, shown: &str) -> String {
    let mut lines = Vec::new();
    if given.everywhere {
        lines.push(cat.get(shortcuts::GIVEN_EVERYWHERE).replace("{key}", shown));
    }
    if let Some(s) = given.inside {
        lines.push(
            cat.get(shortcuts::GIVEN_INSIDE)
                .replace("{key}", shown)
                .replace("{what}", &cat.get(s.msgid)),
        );
    }
    lines.join("\n")
}

/// The desktop's other keys that open Scour, a line each.
fn others(cat: &Catalogue, others: &[(String, Key)]) -> String {
    others
        .iter()
        .map(|(name, key)| {
            cat.get(shortcuts::GIVEN_OTHER)
                .replace("{key}", &label(key))
                .replace("{name}", name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first-run line: only where a key can be written, where none is, not
/// even another of the desktop's, and where no face has offered it before.
pub fn nudge(
    status: Option<&Result<Status, Error>>,
    can_bind: bool,
    seen: bool,
    others: bool,
) -> bool {
    !seen && can_bind && !others && matches!(status, Some(Ok(Status::Unbound)))
}

/// A parse failure in the reader's language. The two carrying a word keep it.
fn spelt(cat: &Catalogue, e: &KeyError) -> String {
    match e {
        KeyError::Empty => cat.get("no key given").into_owned(),
        KeyError::NoKey => cat.get("a key has to follow the modifiers").into_owned(),
        KeyError::OnlyModifiers => cat.get("modifiers alone are not a key").into_owned(),
        KeyError::UnknownModifier(m) => cat.get("not a modifier: {m}").replace("{m}", m),
    }
}

/// Why the desktop refused. A tool's own words are left as the tool said them.
fn why(cat: &Catalogue, e: &Error) -> String {
    match e {
        Error::Unsupported => cat
            .get("this desktop cannot be bound from here")
            .into_owned(),
        Error::Sandboxed => cat
            .get("a sandboxed program cannot bind a key")
            .into_owned(),
        // A sentence of the catalogue's: what this system's keys can be.
        Error::Refused(why) => cat.get(why).into_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
