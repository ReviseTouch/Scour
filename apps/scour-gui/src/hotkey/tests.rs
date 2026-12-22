use super::*;

#[cfg(not(target_os = "macos"))]
fn english() -> Catalogue {
    Catalogue::for_language("en")
}

#[test]
fn the_first_run_line_is_offered_once_and_only_where_it_can_be_taken() {
    let unbound = Ok(Status::Unbound);
    assert!(
        nudge(Some(&unbound), true, false, false),
        "the one case it shows"
    );
    // Another of the desktop's keys already opens Scour.
    assert!(!nudge(Some(&unbound), true, false, true));

    // Already offered, by this face or another.
    assert!(!nudge(Some(&unbound), true, true, false));
    // A desktop this program cannot write to: the row says what to bind by
    // hand, and the line would be an offer it cannot keep.
    assert!(!nudge(Some(&unbound), false, false, false));
    let cannot = Ok(Status::CannotBind {
        command: "scour-open".into(),
    });
    assert!(!nudge(Some(&cannot), false, false, false));
    // Something is already bound: there is nothing to offer.
    let bound = Ok(Status::Bound(Key::parse("super+f").expect("super+f")));
    assert!(!nudge(Some(&bound), true, false, false));
    // Nothing asked yet, and an answer that was an error.
    assert!(!nudge(None, true, false, false));
    let broken: Result<Status, Error> = Err(Error::Tool("gsettings: no".into()));
    assert!(!nudge(Some(&broken), true, false, false));
}

#[test]
#[cfg(not(target_os = "macos"))] // a Mac shows keys in its signs: `desktop_label_on`
fn the_row_says_the_state_as_the_table_writes_keys() {
    let cat = english();
    let bound = Ok(Status::Bound(Key::parse("Ctrl+Alt+S").expect("key")));
    let row = shown(&cat, Some(&bound));
    assert_eq!(row.state, "Ctrl+Alt+S");
    assert!(row.bound);
    assert!(row.command.is_empty());

    let row = shown(&cat, Some(&Ok(Status::Unbound)));
    assert_eq!(row.state, "not bound");
    assert!(!row.bound);

    // The one state that hands a command over instead.
    let cannot = Ok(Status::CannotBind {
        command: "flatpak run com.revisetouch.Scour".into(),
    });
    let row = shown(&cat, Some(&cannot));
    assert_eq!(row.command, "flatpak run com.revisetouch.Scour");
    assert!(row.state.ends_with(':'), "{}", row.state);

    // Nothing is claimed before a worker has answered.
    assert!(shown(&cat, None).state.is_empty());
    // A tool's refusal is the tool's own words.
    let refused: Result<Status, Error> = Err(Error::Tool("gsettings: no such schema".into()));
    assert_eq!(
        shown(&cat, Some(&refused)).state,
        "gsettings: no such schema"
    );
}

/// The keys Scour comes with and offers take nothing from Scour's own window
/// and nothing every program has.
#[test]
fn the_keys_offered_cost_nothing() {
    let none = scour_ui::shortcuts::Custom::new();
    for text in scour_hotkey::Os::this().examples() {
        let key = Key::parse(text).expect(text);
        let has = |m| key.modifiers().contains(&m);
        let cost = shortcuts::given(
            Face::Window,
            &none,
            has(Modifier::Super),
            has(Modifier::Ctrl),
            has(Modifier::Alt),
            has(Modifier::Shift),
            &shortcuts::from_desktop(key.key()),
        );
        assert!(cost.refused.is_none() && !cost.everywhere, "{text}");
        assert!(cost.inside.is_none(), "{text}: {:?}", cost.inside);
    }
}

#[test]
#[cfg(not(target_os = "macos"))] // a Mac's ⌘ is the table's Ctrl
fn a_key_pressed_is_told_what_it_costs_in_the_readers_words() {
    let cat = Catalogue::for_language("tr");
    let none = scour_ui::shortcuts::Custom::new();
    let copy = shortcuts::given(Face::Window, &none, false, true, false, false, "c");
    let said = costs(&cat, &copy, "Ctrl+C");
    assert!(said.contains("Ctrl+C") && !said.contains("{key}"), "{said}");
    // Ctrl+F is both: every program's, and the query's inside Scour.
    let find = shortcuts::given(Face::Window, &none, false, true, false, false, "f");
    let said = costs(&cat, &find, "Ctrl+F");
    assert_eq!(said.lines().count(), 2, "{said}");
    assert!(
        said.contains(&*cat.get("Back to the query, all of it selected")),
        "{said}"
    );
    let free = shortcuts::given(Face::Window, &none, true, false, false, false, "f");
    assert_eq!(costs(&cat, &free, "Super+F"), "");

    let key = Key::parse("ctrl+\"").expect("key");
    let said = others(&cat, &[("Scour (Ctrl+\")".into(), key)]);
    assert!(
        said.contains("Ctrl+\"") && said.contains("Scour (Ctrl+\")"),
        "{said}"
    );
}

/// Every msgid this row can show, in every language that is translated.
#[test]
fn the_keyboard_row_has_a_word_in_every_translated_language() {
    const SAID: [&str; 26] = [
        "Keyboard shortcut",
        "not bound",
        "Bind",
        "Change",
        "Remove",
        "Copy",
        "It takes effect after the next login.",
        "Open Scour from anywhere: bind Super+F",
        "Bind Super+F",
        "Open Scour with its key from the moment you log in: start Scour at login?",
        "Start at login",
        "Not now",
        "This desktop cannot be bound from here. Bind a key of your choice to:",
        "no key given",
        "a key has to follow the modifiers",
        "modifiers alone are not a key",
        "press the key…",
        shortcuts::GIVEN_ALONE,
        shortcuts::GIVEN_ALONE_MAC,
        shortcuts::GIVEN_EVERYWHERE,
        shortcuts::GIVEN_INSIDE,
        shortcuts::GIVEN_UNSEEN,
        shortcuts::GIVEN_OTHER,
        shortcuts::GIVEN_CLICK,
        scour_hotkey::WINDOWS_REFUSED,
        scour_hotkey::MAC_REFUSED,
    ];
    let translated: Vec<Catalogue> = scour_i18n::LANGUAGES
        .iter()
        .map(|(tag, _)| Catalogue::for_language(tag))
        .filter(Catalogue::is_translated)
        .collect();
    assert!(!translated.is_empty(), "no shipped language is translated");
    for c in translated {
        for msgid in SAID {
            assert!(c.has(msgid), "{} has no word for {msgid:?}", c.locale());
        }
        // The one with a word in it has to keep the word.
        assert!(c.has("not a modifier: {m}"));
        assert!(
            c.get("not a modifier: {m}").contains("{m}"),
            "{} dropped the placeholder",
            c.locale()
        );
        assert!(c.has("this desktop cannot be bound from here"));
        assert!(c.has("a sandboxed program cannot bind a key"));
    }
}

#[test]
#[cfg(not(target_os = "macos"))] // a Mac shows keys in its signs: `desktop_label_on`
fn a_press_is_spelt_for_the_desktop_and_shown_as_the_table() {
    let key = Key::parse(&spelling(true, false, false, false, "f")).expect("key");
    assert_eq!(key.gnome(), "<Super>f");
    assert_eq!(label(&key), "Super+F");
    // On a keyboard where `"` takes Shift, the Shift is the sign's.
    let quote = Key::parse(&spelling(false, true, false, true, "\"")).expect("key");
    assert_eq!(quote.gnome(), "<Control>quotedbl");
    assert_eq!(label(&quote), "Ctrl+\"");
    let down = Key::parse(&spelling(false, false, true, false, "↓")).expect("key");
    assert_eq!(label(&down), "Alt+↓");
}
