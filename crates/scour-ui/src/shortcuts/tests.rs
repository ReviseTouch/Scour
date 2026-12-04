use super::*;
use crate::menu::ITEMS;

/// The menu prints a key beside an item; that key must be one the face
/// answers, or the menu teaches a key that does nothing. It did: `Space` and
/// `Delete` in the window, where the caret never leaves the query.
#[test]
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
        let lines = lines(face);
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
