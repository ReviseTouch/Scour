use super::*;
#[cfg(not(target_os = "macos"))]
use crate::menu::ITEMS;

/// The menu prints a key beside an item; that key must be one the face
/// answers, or the menu teaches a key that does nothing. It did: `Space` and
/// `Delete` in the window, where the caret never leaves the query.
#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn every_key_the_menu_prints_is_in_the_table_for_that_face() {
    for face in [Face::Window, Face::Page] {
        for item in ITEMS
            .iter()
            .filter(|i| !i.key.is_empty() && !i.except.contains(&face))
        {
            let found = KEYS
                .iter()
                .any(|s| alternatives(s.keys(face)).any(|k| k == item.key));
            assert!(
                found,
                "the {} menu prints {} for {:?}, and no key in the table is it",
                face.name(),
                item.key,
                item.msgid
            );
        }
    }
}

/// A key does one thing per face, or one of the two is a lie.
#[test]
fn no_key_does_two_things_on_one_face() {
    for face in [Face::Window, Face::Page] {
        let mut seen: Vec<&str> = Vec::new();
        for s in KEYS {
            for k in alternatives(s.keys(face)) {
                assert!(!seen.contains(&k), "{k} twice on the {}", face.name());
                seen.push(k);
            }
        }
    }
}

/// A line with no key on either face is a line nobody can use.
#[test]
fn every_line_has_a_key_somewhere_and_says_what_it_does() {
    for s in KEYS {
        assert!(!(s.window.is_empty() && s.page.is_empty()), "{}", s.msgid);
        assert!(!s.msgid.is_empty());
        for k in alternatives(s.window).chain(alternatives(s.page)) {
            assert_eq!(k, k.trim(), "{k:?} has stray spaces");
        }
    }
}

/// A heading on the first line of each group and nowhere else, and every
/// group shown on both faces.
#[test]
fn each_group_is_headed_once_on_each_face() {
    for face in [Face::Window, Face::Page] {
        let lines = lines(face, &Custom::new());
        for group in Group::ALL {
            let headed = lines.iter().filter(|l| l.heading == group.msgid()).count();
            assert_eq!(headed, 1, "{:?} on the {}", group, face.name());
        }
        assert!(!lines[0].heading.is_empty());
        let count = KEYS.iter().filter(|s| !s.keys(face).is_empty()).count();
        assert_eq!(lines.len(), count);
    }
}

#[test]
fn alternatives_are_two_spaces_apart() {
    assert_eq!(
        alternatives("F1  Ctrl+/").collect::<Vec<_>>(),
        ["F1", "Ctrl+/"]
    );
    assert_eq!(alternatives("Alt+1 … 9").collect::<Vec<_>>(), ["Alt+1 … 9"]);
    assert_eq!(alternatives("").count(), 0);
}

/// The terms are one list under two headings, each said once, and every line
/// shows something and says what it does.
#[test]
fn the_terms_open_with_a_heading_and_each_line_says_something() {
    assert!(!TERMS[0].heading.is_empty());
    let headings: Vec<&str> = TERMS
        .iter()
        .map(|l| l.heading)
        .filter(|h| !h.is_empty())
        .collect();
    assert_eq!(headings, ["Words and signs", "Field terms"]);
    for l in TERMS {
        assert!(!l.keys.is_empty() && !l.msgid.is_empty(), "{l:?}");
    }
}

/// A menu item and the line with its key are one thing, by id: that is how
/// the menu prints the key somebody chose instead of the table's.
#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn a_menu_items_key_is_the_line_of_the_same_id() {
    for face in [Face::Window, Face::Page] {
        for item in ITEMS
            .iter()
            .filter(|i| !i.key.is_empty() && !i.except.contains(&face))
        {
            let line = KEYS
                .iter()
                .find(|s| alternatives(s.keys(face)).any(|k| k == item.key))
                .unwrap();
            assert!(
                line.fixed || line.id == item.id,
                "{} prints {} of the line {}",
                item.id,
                item.key,
                line.id
            );
        }
    }
}

#[test]
fn ids_are_one_each() {
    for (i, s) in KEYS.iter().enumerate() {
        assert!(!KEYS[..i].iter().any(|o| o.id == s.id), "{} twice", s.id);
    }
}

/// The table's own keys are keys a line could be given, or a reset could put
/// back something nobody could have chosen.
#[test]
fn every_key_the_table_gives_could_be_chosen() {
    for face in [Face::Window, Face::Page] {
        for s in KEYS.iter().filter(|s| !s.fixed) {
            for k in alternatives(s.keys(face)) {
                assert_eq!(refuse(face, k), None, "{k} on the {}", face.name());
            }
        }
    }
}

#[test]
fn a_chord_is_named_as_the_table_writes_it() {
    assert_eq!(chord(true, false, true, "c"), "Ctrl+Shift+C");
    assert_eq!(chord(true, false, false, "C"), "Ctrl+C");
    // The Shift that made a sign is the layout's business, not the key's.
    assert_eq!(chord(true, false, true, "/"), "Ctrl+/");
    assert_eq!(chord(false, true, false, "↓"), "Alt+↓");
    assert_eq!(chord(true, true, true, "F5"), "Ctrl+Alt+Shift+F5");
}

#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn what_types_moves_or_is_kept_cannot_be_chosen() {
    for k in [
        "K",
        "Shift+K",
        "Enter",
        "Esc",
        "↓",
        "Shift+↓",
        "Space",
        "Backspace",
        "Tab",
    ] {
        assert!(refuse(Face::Window, k).is_some(), "{k}");
    }
    for k in [
        "Ctrl+A", "Ctrl+V", "Ctrl+Z", "Alt+3", "Ctrl+3", "Ctrl+0", "Ctrl+=",
    ] {
        assert!(refuse(Face::Window, k).is_some(), "{k}");
    }
    assert!(refuse(Face::Page, "Ctrl+T").is_some());
    assert_eq!(refuse(Face::Window, "Ctrl+T"), None);
    for k in [
        "Ctrl+K",
        "Alt+K",
        "F4",
        "Shift+F4",
        "Ctrl+Shift+K",
        "Insert",
    ] {
        assert_eq!(refuse(Face::Window, k), None, "{k}");
    }
}

/// A key is one line's: giving it to another takes it from the first, which
/// keeps the rest of its keys; a reset gives back what nobody took since.
#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn a_key_given_moves_and_a_reset_gives_back_what_is_free() {
    let w = Face::Window;
    let mut custom = Custom::new();
    assert_eq!(action(w, &custom, "Ctrl+H"), Some("past"));

    let took = bind(w, &mut custom, "grep", "Ctrl+H").unwrap();
    assert_eq!(took.map(|s| s.id), Some("past"));
    assert_eq!(action(w, &custom, "Ctrl+H"), Some("grep"));
    assert_eq!(effective(w, &custom, find("grep").unwrap()), "Ctrl+H");
    assert_eq!(effective(w, &custom, find("past").unwrap()), "Alt+↓");
    // The old keys of grep are nobody's now.
    assert_eq!(action(w, &custom, "Ctrl+G"), None);

    // Past back to its table: less Ctrl+H, which grep has.
    reset(&mut custom, "past");
    assert_eq!(effective(w, &custom, find("past").unwrap()), "Alt+↓");
    reset(&mut custom, "grep");
    assert_eq!(
        effective(w, &custom, find("past").unwrap()),
        "Alt+↓  Ctrl+H"
    );
    assert!(custom.is_empty());

    // The table's own key again is no change at all.
    bind(w, &mut custom, "rename", "F4").unwrap();
    assert!(
        lines(w, &custom)
            .iter()
            .any(|r| r.id == "rename" && r.changed)
    );
    bind(w, &mut custom, "rename", "F2").unwrap();
    assert!(custom.is_empty());

    assert!(
        bind(w, &mut custom, "open", "Ctrl+K").is_err(),
        "a fixed line"
    );
    assert!(bind(w, &mut custom, "rename", "K").is_err());
}

#[test]
fn the_menu_prints_the_key_in_force() {
    let mut custom = Custom::new();
    assert_eq!(menu_key(Face::Window, &custom, "rename", "F2"), "F2");
    bind(Face::Window, &mut custom, "rename", "F4").unwrap();
    assert_eq!(menu_key(Face::Window, &custom, "rename", "F2"), "F4");
    assert_eq!(menu_key(Face::Window, &custom, "open", "Enter"), "Enter");
    assert_eq!(menu_key(Face::Window, &custom, "send", ""), "");
}

#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn a_key_that_opens_scour_is_told_what_it_costs() {
    let none = Custom::new();
    let g = |sup, ctrl, alt, shift, key| given(Face::Window, &none, sup, ctrl, alt, shift, key);
    assert_eq!(
        g(false, false, false, false, "F").refused,
        Some(GIVEN_ALONE)
    );
    assert_eq!(g(false, false, false, true, "F").refused, Some(GIVEN_ALONE));
    let free = |x: Given| x.refused.is_none() && !x.everywhere && x.inside.is_none();
    assert!(free(g(false, false, false, false, "F9")));
    assert!(free(g(true, false, false, false, "F")));
    let copy = g(false, true, false, false, "C");
    assert!(copy.everywhere);
    let find_it = g(false, true, false, false, "F");
    assert_eq!(find_it.inside.map(|s| s.id), Some("query"));
    assert!(free(g(false, true, false, false, "\"")));
    // A line given another key no longer holds the old one.
    let mut moved = Custom::new();
    moved.insert("query".into(), "F3".into());
    let after = given(Face::Window, &moved, false, true, false, false, "L");
    assert!(after.inside.is_none());
}

/// A Mac's window answers ⌘ where the table says Ctrl, and none of its keys
/// hold ⌃.
#[test]
#[cfg(target_os = "macos")]
fn on_a_mac_a_key_that_opens_scour_costs_what_command_costs() {
    let none = Custom::new();
    let g = |sup, ctrl, alt, shift, key| given(Face::Window, &none, sup, ctrl, alt, shift, key);
    let grep = g(true, false, false, true, "F");
    assert_eq!(grep.inside.map(|s| s.id), Some("grep"));
    assert!(!grep.everywhere);
    let full = g(true, false, true, false, "F");
    assert_eq!(full.inside.map(|s| s.id), Some("full"));
    assert!(g(true, false, false, false, "H").everywhere);
    let free = |x: Given| x.refused.is_none() && !x.everywhere && x.inside.is_none();
    assert!(free(g(false, true, true, false, "F")));
    assert!(free(g(false, true, false, false, "C")));
    assert_eq!(
        g(false, false, false, true, "F").refused,
        Some(GIVEN_ALONE_MAC)
    );
}

#[test]
fn a_key_reads_back_from_the_desktops_spelling() {
    // `scour-hotkey`'s spelling of each, after it has read the table's name.
    for (table, desktop) in [
        ("C", "c"),
        ("F2", "F2"),
        ("Space", "space"),
        ("Enter", "return"),
        ("Esc", "escape"),
        ("PgUp", "pageup"),
        ("PgDn", "pagedown"),
        ("Delete", "delete"),
        ("Tab", "tab"),
        ("\"", "\""),
        ("/", "/"),
    ] {
        assert_eq!(from_desktop(desktop), table);
    }
    for (table, desktop) in [("↑", "up"), ("↓", "down"), ("←", "left"), ("→", "right")] {
        assert_eq!(to_desktop(table), desktop);
        assert_eq!(from_desktop(desktop), table);
    }
}

#[test]
#[cfg(not(target_os = "macos"))] // the table as written; a Mac's window: `MAC`
fn a_tip_is_what_is_left_to_press_with_the_held_key() {
    let none = Custom::new();
    assert_eq!(tip(Face::Window, &none, "grep", "ctrl"), "G");
    assert_eq!(tip(Face::Window, &none, "grep-swap", "ctrl"), "⇧G");
    assert_eq!(tip(Face::Window, &none, "details", "alt"), "P");
    assert_eq!(tip(Face::Window, &none, "details", "ctrl"), "");
    // Ctrl+Alt+C is neither Ctrl's alone nor Alt's alone.
    assert_eq!(tip(Face::Window, &none, "copy-folder", "ctrl"), "");
    assert_eq!(tip(Face::Window, &none, "copy-folder", "alt"), "");
    let mut moved = Custom::new();
    moved.insert("grep".into(), "Alt+I".into());
    assert_eq!(tip(Face::Window, &moved, "grep", "ctrl"), "");
    assert_eq!(tip(Face::Window, &moved, "grep", "alt"), "I");
}

/// A Mac's window: a key once, none that macOS takes first, none that is
/// Option and a letter (it types there), and each one a person could choose.
#[test]
fn a_macs_window_keeps_clear_of_what_macos_and_option_do() {
    let mut seen: Vec<&str> = Vec::new();
    for s in KEYS {
        for k in alternatives(s.keys_on(Face::Window, true)) {
            assert!(!seen.contains(&k), "{k} twice on a Mac");
            seen.push(k);
            assert!(!MAC_KEPT.contains(&k), "{k} is macOS's on a Mac");
            if !s.fixed {
                assert_eq!(refuse_on(Face::Window, k, true), None, "{k} on a Mac");
            }
        }
    }
    for (id, keys) in MAC {
        let s = find(id).unwrap_or_else(|| panic!("{id} is no line"));
        assert!(!s.window.is_empty(), "{id} has no window");
        assert_ne!(s.window, *keys, "{id} is the table's already");
    }
}

#[test]
fn a_mac_refuses_what_macos_takes_and_what_option_types() {
    let mac = |k| refuse_on(Face::Window, k, true);
    assert_eq!(mac("Ctrl+Space"), Some("macOS keeps that key for itself"));
    assert_eq!(mac("F11"), Some("macOS keeps that key for itself"));
    for k in ["Alt+P", "Alt+Shift+K", "Alt+7"] {
        assert!(mac(k).is_some_and(|w| w.starts_with("On a Mac")), "{k}");
    }
    assert!(mac("Ctrl+Alt+4").is_some(), "the columns' family");
    assert_eq!(mac("Alt+↓"), None, "Option with an arrow types nothing");
    // Elsewhere, and on the page, none of it.
    assert_eq!(refuse_on(Face::Window, "Ctrl+Space", false), None);
    assert_eq!(refuse_on(Face::Page, "Alt+P", true), None);
}

#[test]
fn a_mac_shows_its_keys_in_its_own_signs() {
    assert_eq!(shown_on("Ctrl+Shift+P  Alt+Enter", true), "⇧⌘P  ⌥⏎");
    assert_eq!(shown_on("Ctrl+Backspace  Delete", true), "⌘⌫  ⌦");
    assert_eq!(shown_on("Ctrl+Alt+1 … 9", true), "⌥⌘1 … 9");
    assert_eq!(shown_on("Ctrl+=  Ctrl+-  Ctrl+0", true), "⌘=  ⌘-  ⌘0");
    assert_eq!(shown_on("Ctrl++", true), "⌘+");
    assert_eq!(shown_on("", true), "");
    assert_eq!(shown_on("Ctrl+Shift+P", false), "Ctrl+Shift+P");
}

#[test]
fn a_macs_sentences_name_its_keys() {
    let cases = [
        ("Search inside files (Ctrl+G)", "Search inside files (⌘G)"),
        (
            "Yan yana birden çok arama. Ctrl+T yenisini açar.",
            "Yan yana birden çok arama. ⌘T yenisini açar.",
        ),
        (
            "click: add or take away · Alt+click: leave out",
            "click: add or take away · ⌥-click: leave out",
        ),
        ("Ctrl+tık: birden çok", "⌘-tık: birden çok"),
        ("Ctrl + ve Ctrl - ile de olur.", "⌘ + ve ⌘ - ile de olur."),
        (
            "Tık: yalnız bu klasör. Ctrl: bunu da ekle. Alt: bunu dışarıda bırak.",
            "Tık: yalnız bu klasör. ⌘: bunu da ekle. ⌥: bunu dışarıda bırak.",
        ),
        ("hold Ctrl or Alt with it", "hold ⌘ or ⌥ with it"),
        ("Ctrl+G'yi bas, Ctrl+T.", "⌘G'yi bas, ⌘T."),
        (
            "Space or Enter adds; Alt+Enter leaves it out",
            "Space or Enter adds; ⌥⏎ leaves it out",
        ),
        // A lone Alt with no lone Ctrl beside it is a word.
        ("Alt klasörler", "Alt klasörler"),
        (
            "Scour'u her yerden aç: Super+F'yi bağla",
            "Scour'u her yerden aç: Super+F'yi bağla",
        ),
    ];
    for (said, mac) in cases {
        assert_eq!(mac_words(said), mac, "{said}");
    }
}

#[test]
fn a_macs_desktop_key_is_named_as_macos_names_it() {
    let mac = |sup, ctrl, alt, shift, key| desktop_label_on(true, sup, ctrl, alt, shift, key);
    assert_eq!(mac(true, false, false, true, "f"), "⇧⌘F");
    assert_eq!(mac(true, false, false, false, "\""), "⌘\"");
    assert_eq!(mac(false, true, false, false, "\""), "⌃\"");
    assert_eq!(mac(true, true, false, true, "space"), "⌃⇧⌘Space");
    assert_eq!(
        desktop_label_on(false, true, false, false, true, "f"),
        "Super+Shift+F"
    );
}
