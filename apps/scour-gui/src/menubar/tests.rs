use super::*;
use crate::wiring::keys;
use scour_core::Catalog;
use scour_i18n::Catalogue;
use scour_ui::faces::Face;
use scour_ui::shortcuts::{self, KEYS};

fn all() -> impl Iterator<Item = &'static Item> {
    MENUS.iter().flat_map(|(_, items)| items.iter())
}

/// The bar is a table, so nothing names its words for a reader of the
/// catalogue: asked here. The first menu wears the program's name.
#[test]
fn every_line_has_words_in_every_translated_language() {
    for c in scour_i18n::LANGUAGES
        .iter()
        .map(|(tag, _)| Catalogue::for_language(tag))
        .filter(Catalogue::is_translated)
    {
        let titles = MENUS.iter().skip(1).map(|(title, _)| *title);
        for msgid in titles.chain(all().filter(|it| it.1 != Does::Rule).map(words)) {
            assert!(c.has(msgid), "{}: no word for {msgid:?}", c.locale());
        }
    }
}

#[test]
fn every_line_is_one_the_window_has_on_a_mac() {
    for it in all() {
        if let Does::Line(id) = it.1 {
            let line = shortcuts::find(id).unwrap_or_else(|| panic!("{id} is no line"));
            assert!(!line.keys_on(Face::Window, true).is_empty(), "{id}");
            assert!(!line.fixed, "{id}: the window is not asked for it by name");
        }
    }
}

/// A line whose key the bar cannot say would be there without one.
#[test]
fn every_key_of_a_macs_window_can_be_shown_and_no_two_lines_show_one() {
    for s in KEYS {
        for key in shortcuts::alternatives(s.keys_on(Face::Window, true)) {
            assert!(
                key.contains('…') || equivalent(key).is_some(),
                "{}: {key}",
                s.id
            );
        }
    }
    let mut seen = Vec::new();
    for it in all() {
        let chord = match it.1 {
            Does::Line(id) => shown(shortcuts::find(id).expect(id).keys_on(Face::Window, true)),
            Does::Key(chord, _) | Does::System(_, chord) => chord,
            _ => continue,
        };
        let Some(key) = equivalent(chord) else {
            assert_eq!(chord, "", "{}", words(it));
            continue;
        };
        assert!(!seen.contains(&key), "{chord} is on two lines");
        seen.push(key);
    }
}

#[test]
fn a_key_is_said_as_appkit_holds_it() {
    let held = |command, option, shift, control| Held {
        command,
        option,
        shift,
        control,
    };
    for (chord, key, with) in [
        ("Ctrl+T", "t", held(true, false, false, false)),
        ("Ctrl+Shift+P", "p", held(true, false, true, false)),
        ("Ctrl+Alt+F", "f", held(true, true, false, false)),
        ("Meta+Ctrl+F", "f", held(true, false, false, true)),
        ("Ctrl+Backspace", "\u{8}", held(true, false, false, false)),
        ("Ctrl+=", "=", held(true, false, false, false)),
        ("F1", "\u{F704}", Held::default()),
        ("F12", "\u{F70F}", Held::default()),
    ] {
        assert_eq!(equivalent(chord), Some((key.into(), with)), "{chord}");
    }
    assert_eq!(equivalent(""), None);
    assert_eq!(shown("F1  Ctrl+/"), "Ctrl+/");
    assert_eq!(shown("Ctrl+Shift+P  Alt+Enter"), "Ctrl+Shift+P");
    assert_eq!(shown("F2"), "F2");
}

/// Picked with the pointer, a line does what its key does — also once its key
/// was taken away — and leaves nothing in the query.
#[test]
fn a_picked_line_is_done_by_the_field_and_types_nothing() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let (w, _) = crate::scroll_tests::window();
    w.on_key_act(keys::act_of);
    let said: Rc<RefCell<Vec<String>>> = Rc::default();
    let note = |what: &'static str| {
        let said = Rc::clone(&said);
        move |with: String| said.borrow_mut().push(format!("{what} {with}"))
    };
    let (typed, tool, tab, zoom, row) = (
        note("typed"),
        note("tool"),
        note("tab"),
        note("zoom"),
        note("row"),
    );
    w.on_query_changed(move |q| typed(q.into()));
    w.on_tool_clicked(move |what| tool(what.into()));
    w.on_tab_new(move || tab("new".into()));
    w.on_zoom_step(move |by| zoom(by.to_string()));
    w.on_key_action(move |id| row(id.into()));

    let ticked = |does| state(&w, does).1;
    let was = ticked(Does::Line("sidebar"));
    keys::ask(&w, "sidebar");
    assert_ne!(ticked(Does::Line("sidebar")), was);
    for line in ["settings", "csv", "tab-new", "copy-name"] {
        assert!(state(&w, Does::Line(line)).0, "{line}");
        keys::ask(&w, line);
    }
    for chord in ["Ctrl+=", "Ctrl+-", "Ctrl+0"] {
        keys::press(&w, chord);
    }
    assert_eq!(
        said.borrow().join(", "),
        "tool settings, tool export, tab new, row copy-name, zoom 1, zoom -1, zoom 0"
    );
    assert!(!state(&w, Does::Line("full")).0, "no preview is open");
}
