//! The bar as AppKit's objects.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags,
    NSMenu, NSMenuItem,
};
use objc2_foundation::NSString;
use scour_i18n::Catalogue;
use scour_ui::faces::Face;
use scour_ui::shortcuts;
use slint::ComponentHandle;

use super::{Does, Held, MENUS, equivalent, shown, state, words};
use crate::wiring::keys;
use crate::{MainWindow, resident, t};

thread_local! {
    /// The bar in use. An item holds its target weakly, and that is the bar.
    static BAR: RefCell<Option<Retained<Bar>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSMenu asks nothing of a subclass but its own initialisers, and
    // this one has no `Drop`.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScourMenuBar"]
    struct Bar;

    impl Bar {
        /// Asked of the bar before the window hears of a key held with ⌘.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_pressed(&self, event: &NSEvent) -> bool {
            let ours = in_front().is_some() && is_the_windows(event);
            // SAFETY: NSMenu's own, with what it was called with.
            !ours && unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(picked:))]
        fn picked(&self, item: &NSMenuItem) {
            let Some(does) = does_of(item) else { return };
            if let (Does::Key(_, system), true) = (does, a_panel_is_in_front()) {
                let app = NSApplication::sharedApplication(self.mtm());
                // SAFETY: an action with a sender, sent to whoever answers it.
                unsafe { app.sendAction_to_from(Sel::register(system), None, Some(item)) };
                return;
            }
            // Out of AppKit's handling of the press before the window is
            // drawn again.
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = resident::window() {
                    run(&w, does);
                }
            });
        }

        /// Asked of every line as its menu opens, and before a pick.
        #[unsafe(method(validateMenuItem:))]
        fn stands(&self, item: &NSMenuItem) -> bool {
            match (does_of(item), resident::window()) {
                (Some(Does::Key(_, system)), _) if a_panel_is_in_front() => !system.is_empty(),
                (Some(_), _) if a_panel_is_in_front() => false,
                (Some(does), Some(w)) => {
                    let (enabled, ticked) = state(&w, does);
                    item.setState(if ticked {
                        NSControlStateValueOn
                    } else {
                        NSControlStateValueOff
                    });
                    enabled
                }
                _ => true,
            }
        }
    }
);

/// Scour's window, when it is the one the keyboard goes to.
fn in_front() -> Option<MainWindow> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let w = resident::window()?;
    let own = resident::with_view(&w, |view| view.window())??;
    (app.keyWindow()? == own).then_some(w)
}

/// Whether a window of the system's has the keyboard: a folder being chosen.
fn a_panel_is_in_front() -> bool {
    MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).keyWindow())
        .is_some()
        && in_front().is_none()
}

/// Whether a press is one the window answers itself: a key of the bar's that
/// is not the system's.
fn is_the_windows(event: &NSEvent) -> bool {
    let held = of_flags(event.modifierFlags());
    let typed = [event.characters(), event.charactersIgnoringModifiers()]
        .map(|s| s.map(|s| s.to_string().to_lowercase()));
    let is = |chord: &str| {
        equivalent(chord).is_some_and(|(key, with)| {
            with == held && typed.iter().any(|t| t.as_deref() == Some(key.as_str()))
        })
    };
    let custom = keys::custom();
    MENUS
        .iter()
        .flat_map(|(_, items)| items.iter())
        .any(|(_, does)| match does {
            Does::Key(chord, _) => is(chord),
            Does::Line(id) => shortcuts::find(id).is_some_and(|s| {
                shortcuts::alternatives(&shortcuts::effective(Face::Window, &custom, s)).any(is)
            }),
            _ => false,
        })
}

const HELD: [(NSEventModifierFlags, fn(&mut Held) -> &mut bool); 4] = [
    (NSEventModifierFlags::Command, |h| &mut h.command),
    (NSEventModifierFlags::Option, |h| &mut h.option),
    (NSEventModifierFlags::Shift, |h| &mut h.shift),
    (NSEventModifierFlags::Control, |h| &mut h.control),
];

fn of_flags(flags: NSEventModifierFlags) -> Held {
    let mut held = Held::default();
    for (flag, field) in HELD {
        *field(&mut held) = flags.contains(flag);
    }
    held
}

fn to_flags(mut held: Held) -> NSEventModifierFlags {
    HELD.into_iter()
        .filter(|(_, field)| *field(&mut held))
        .fold(NSEventModifierFlags::empty(), |all, (flag, _)| all | flag)
}

/// What one of the bar's own items does, by its tag: its place in [`MENUS`],
/// counted from one. `None` for the system's, which have actions of their own.
fn does_of(item: &NSMenuItem) -> Option<Does> {
    if item.action() != Some(sel!(picked:)) {
        return None;
    }
    let place = usize::try_from(item.tag()).ok()?.checked_sub(1)?;
    MENUS
        .iter()
        .flat_map(|(_, items)| items.iter())
        .nth(place)
        .map(|(_, does)| *does)
}

/// A line picked: done as its key would do it, with the window in sight.
fn run(w: &MainWindow, does: Does) {
    use i_slint_backend_winit::WinitWindowAccessor;
    let away = w.window().with_winit_window(|ww| ww.is_minimized()) != Some(Some(false));
    if away || !w.window().is_visible() {
        crate::start::present(w);
    }
    match does {
        Does::Line(id) => keys::ask(w, id),
        Does::Row(id) => w.invoke_key_action(id.into()),
        Does::Page(section) => w.invoke_tool_clicked(section.into()),
        Does::Key(chord, _) => keys::press(w, chord),
        Does::Rule | Does::System(..) | Does::Services => {}
    }
}

/// The bar built again, in the catalogue's words and with the keys in force:
/// at the start, when a language is picked and when a key is moved.
pub(crate) fn draw(cat: &Catalogue) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: NSMenu's designated initialiser.
    let bar: Retained<Bar> =
        unsafe { msg_send![Bar::alloc(mtm), initWithTitle: &*NSString::new()] };
    let custom = keys::custom();
    let mut place = 0;
    for (title, items) in MENUS {
        let title = NSString::from_str(&t(cat, title));
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
        for it in *items {
            place += 1;
            let (action, chord) = match it.1 {
                Does::Rule => {
                    menu.addItem(&NSMenuItem::separatorItem(mtm));
                    continue;
                }
                Does::Services => (None, String::new()),
                Does::System(action, chord) => (Some(Sel::register(action)), chord.to_string()),
                Does::Key(chord, _) => (Some(sel!(picked:)), chord.to_string()),
                Does::Line(id) => {
                    let keys = shortcuts::find(id)
                        .map(|s| shortcuts::effective(Face::Window, &custom, s))
                        .unwrap_or_default();
                    (Some(sel!(picked:)), shown(&keys).to_string())
                }
                Does::Row(_) | Does::Page(_) => (Some(sel!(picked:)), String::new()),
            };
            let (key, held) = equivalent(&chord).unwrap_or_default();
            // SAFETY: each selector takes its sender and nothing else.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&t(cat, words(it))),
                    action,
                    &NSString::from_str(&key),
                )
            };
            item.setKeyEquivalentModifierMask(to_flags(held));
            if action == Some(sel!(picked:)) {
                item.setTag(place);
                // SAFETY: held weakly by the item; `BAR` keeps it.
                unsafe { item.setTarget(Some(&bar)) };
            }
            if it.1 == Does::Services {
                let offered = NSMenu::new(mtm);
                item.setSubmenu(Some(&offered));
                app.setServicesMenu(Some(&offered));
            }
            menu.addItem(&item);
        }
        let holder = NSMenuItem::new(mtm);
        holder.setTitle(&title);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
        match MENUS[bar.numberOfItems() as usize - 1].0 {
            "Window" => app.setWindowsMenu(Some(&menu)),
            "Help" => app.setHelpMenu(Some(&menu)),
            _ => {}
        }
    }
    app.setMainMenu(Some(&bar));
    BAR.with(|kept| *kept.borrow_mut() = Some(bar));
}

/// `SCOUR_GUI_BAR=1` says the bar as AppKit has it, a line an item: its menu,
/// its words, its key, whether it can be picked, whether it is ticked, and
/// whether the window hears the key. `SCOUR_GUI_BAR=sidebar` picks that line
/// of the table, as the pointer does.
pub(crate) fn tried(line: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else {
        println!("bar: none");
        return;
    };
    for holder in bar.itemArray() {
        let Some(menu) = holder.submenu() else {
            continue;
        };
        menu.update();
        for (i, item) in menu.itemArray().iter().enumerate() {
            // AppKit adds lines of its own, some shown only while a key is held.
            if item.isSeparatorItem() || item.isHidden() || item.isAlternate() {
                continue;
            }
            let does = does_of(&item);
            if does.is_some_and(|d| d == Does::Line(line_named(line))) {
                menu.performActionForItemAtIndex(i as isize);
            }
            println!(
                "bar: {} | {} | {:?} {:?} | {} | {} | {}",
                holder.title(),
                item.title(),
                item.keyEquivalent().to_string(),
                of_flags(item.keyEquivalentModifierMask()),
                if item.isEnabled() { "on" } else { "off" },
                if item.state() == NSControlStateValueOn {
                    "ticked"
                } else {
                    "-"
                },
                if does.is_some() { "ours" } else { "AppKit's" },
            );
        }
    }
}

/// The table's own id for a name said on the command line.
fn line_named(line: &str) -> &'static str {
    shortcuts::find(line).map_or("", |s| s.id)
}
