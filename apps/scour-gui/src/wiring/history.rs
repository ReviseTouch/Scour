//! What was searched before.

use super::*;

pub(crate) fn wire(wiring: &Wiring) {
    let Wiring {
        window,
        cat,
        state,
        menu_path,
        rows,
        link,
        ..
    } = *wiring;
    {
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        let weak = window.as_weak();
        window.on_query_committed(move || {
            stir(&state, &link);
            let query = full_query(&state.borrow());
            remember(&state, &link, &query);
            if let Some(w) = weak.upgrade() {
                w.set_has_past(!state.borrow().past.is_empty());
            }
        });
    }
    {
        let state = Rc::clone(state);
        let weak = window.as_weak();
        window.on_past_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_past_open() {
                w.set_past_open(false);
                return;
            }
            w.set_lens_open(false);
            let lines = past_matching(&state.borrow().past, &state.borrow().query);
            w.set_past_picked(0);
            w.set_past(ModelRc::new(VecModel::from(lines.clone())));
            w.set_past_open(!lines.is_empty());
        });
    }
    {
        let weak = window.as_weak();
        window.on_past_taken(move |line| {
            let Some(w) = weak.upgrade() else { return };
            w.set_past_open(false);
            crate::qwire::put_query(&w, &line);
        });
    }
    // The foot of the list: the history emptied, here and for every face.
    {
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        let weak = window.as_weak();
        window.on_past_cleared(move || {
            let Some(w) = weak.upgrade() else { return };
            state.borrow_mut().past.clear();
            link.send(Ask::Remember {
                change: scour_settings::Change {
                    history: Some(Vec::new()),
                    ..Default::default()
                },
            });
            w.set_past_open(false);
            w.set_has_past(false);
        });
    }
    // The × at the field's end: the whole query, capsules and all.
    {
        let state = Rc::clone(state);
        let weak = window.as_weak();
        window.on_query_cleared(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_past_open(false);
            crate::qwire::write(&w, &state, String::new(), 0);
        });
    }
    {
        let rows = Rc::clone(rows);
        // The row selected in its folder, as the menu's "open its folder" does:
        // opening the folder alone selected nothing.
        window.on_reveal(move |i| {
            if let Some(path) = path_of(&rows, i) {
                scour_openers::reveal(&[
                    crate::archive_extract::disk_container_path(&path).as_path()
                ]);
            }
        });
    }
    {
        let rows = Rc::clone(rows);
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_copy_path(move |i| {
            let cat = cat.borrow().clone();
            let Some(path) = path_of(&rows, i) else {
                return;
            };
            let path = scour_core::path::native(&path);
            match scour_clip::text(&path) {
                Ok(()) => {
                    if let Some(w) = weak.upgrade() {
                        told(&w, t(&cat, "path copied"));
                    }
                }
                Err(e) => {
                    println!("{path}");
                    if let Some(w) = weak.upgrade() {
                        told(&w, format!("{e}").into());
                    }
                }
            }
        });
    }

    // A menu item by its key: about the selected row, so whatever path a
    // menu set aside is dropped first.
    {
        let menu_path = Rc::clone(menu_path);
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_key_action(move |id| {
            menu_path.borrow_mut().take();
            let Some(w) = weak.upgrade() else { return };
            // Not a row's: the query's place, one folder wider.
            if id == "search-up" {
                match scour_ui::query::place_up(&w.get_query()) {
                    Some(text) => {
                        w.set_tab("search".into());
                        crate::qwire::put_query(&w, &text);
                    }
                    None => told(&w, t(&cat.borrow(), "the query names no folder")),
                }
                return;
            }
            w.invoke_menu_pick(id);
        });
    }
    window.on_q_at_end(|text, caret| usize::try_from(caret).is_ok_and(|c| c >= text.len()));
    // Alt and a digit: the heading in that place, pressed.
    {
        let weak = window.as_weak();
        window.on_key_sort(move |digit| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            let Some(n) = digit.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) else {
                return false;
            };
            let heads = w.get_heads();
            // Counted over the headings that sort, as the page counts them.
            let Some(sort) = heads
                .iter()
                .map(|h| h.sort)
                .filter(|s| !s.is_empty())
                .nth(n - 1)
            else {
                return true;
            };
            w.invoke_sort_by(sort);
            true
        });
    }
}
