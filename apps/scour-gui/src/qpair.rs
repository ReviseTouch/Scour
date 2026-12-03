//! Quotes and parentheses in the query field, as `scour_ui::pairs` writes
//! them: in pairs, round a selection, and taken out together.

use std::cell::RefCell;
use std::rc::Rc;

use scour_ui::pairs;

use crate::qwire::{apply_frame_edit, write};
use crate::{MainWindow, State};

fn at(w: &MainWindow, s: &Rc<RefCell<State>>) -> (String, usize, usize) {
    let text = w.get_query().to_string();
    let st = s.borrow();
    let (a, c) = (st.qb.anchor.min(text.len()), st.qb.cursor.min(text.len()));
    (text, a, c)
}

/// A key typed with no selection: true when the pair wrote it.
pub fn typed(w: &MainWindow, s: &Rc<RefCell<State>>, key: &str) -> bool {
    let (text, a, c) = at(w, s);
    a == c && pairs::typed(&text, c, key).is_some_and(|next| apply_frame_edit(w, s, next))
}

/// `"` or `(` over a selection: it goes inside the pair and stays selected.
pub fn wrap(w: &MainWindow, s: &Rc<RefCell<State>>, key: &str) -> bool {
    let (text, a, c) = at(w, s);
    let Some((query, anchor, caret)) = pairs::wrap(&text, a, c, key) else {
        return false;
    };
    write(w, s, query, caret);
    s.borrow_mut().qb.anchor = anchor;
    w.set_anchor_to(anchor as i32);
    w.set_caret_ask(w.get_caret_ask() + 1);
    true
}

/// Backspace with no selection: true when it took a pair or a phrase's quotes.
pub fn backspace(w: &MainWindow, s: &Rc<RefCell<State>>) -> bool {
    let (text, a, c) = at(w, s);
    a == c && pairs::backspace(&text, c).is_some_and(|next| apply_frame_edit(w, s, next))
}
