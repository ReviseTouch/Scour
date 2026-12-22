//! The preview's list of the other files of the previewed one's size, and the
//! press that reads them. A row's `×N` is the index's count; nothing is read
//! here until "Compare" is pressed, and then only the files listed.

use super::*;
use crate::ui::PeekCopy;
use link::{Ask, Link};

use scour_ui::copies::{self, SHOWN};

thread_local! {
    /// The file the list is about and the size its row showed, for the press.
    static ABOUT: RefCell<Option<(String, u64)>> = const { RefCell::new(None) };
}

/// Nothing listed, and nothing to press.
pub(super) fn clear(w: &MainWindow) {
    ABOUT.with(|a| *a.borrow_mut() = None);
    w.set_peek_copies_head(Default::default());
    w.set_peek_copies(ModelRc::default());
    w.set_peek_copies_more(Default::default());
    w.set_peek_copies_can_compare(false);
}

/// The previewed file's copies asked for, when its row says other files share
/// its size; the heading stands from the row's count while the list comes.
pub(super) fn ask(
    w: &MainWindow,
    cat: &Catalogue,
    link: &Link,
    rows: &rows::Rows,
    row: usize,
    path: &str,
) {
    clear(w);
    if !w.get_twins_shown() {
        return;
    }
    let Some((n, size)) = rows.twins_at(row) else {
        return;
    };
    let size = size.max(0) as u64;
    ABOUT.with(|a| *a.borrow_mut() = Some((path.to_owned(), size)));
    w.set_peek_copies_head(head(cat, u64::from(n.saturating_sub(1))).into());
    w.set_word_compare(t(cat, copies::COMPARE));
    link.send(Ask::Copies {
        path: path.to_owned(),
        size,
        read: false,
    });
}

/// The press: the same list again, each file held against this one.
pub(super) fn compare(w: &MainWindow, cat: &Catalogue, link: &Link) {
    let Some((path, size)) = ABOUT.with(|a| a.borrow().clone()) else {
        return;
    };
    w.set_peek_copies_can_compare(false);
    w.set_word_compare(t(cat, copies::COMPARING));
    link.send(Ask::Copies {
        path,
        size,
        read: true,
    });
}

/// The answer, drawn while it is about the file in the preview.
pub(super) fn heard(w: &MainWindow, cat: &Catalogue, path: &str, reply: Response) {
    let about = ABOUT.with(|a| a.borrow().as_ref().map(|(p, _)| p == path));
    if about != Some(true) {
        return;
    }
    let Response::Copies {
        mut others, total, ..
    } = reply
    else {
        // An older service, or a refusal: the heading goes with the list.
        clear(w);
        return;
    };
    let read = others.iter().any(|o| !o.verdict.is_empty());
    // Stable: within a verdict the paths stay in the index's order, and the
    // same files come first, so the ones that matter are the ones in sight.
    others.sort_by_key(|o| copies::rank(&o.verdict));
    let home = std::env::var("HOME").unwrap_or_default();
    let lines: Vec<PeekCopy> = others
        .iter()
        .take(SHOWN)
        .map(|o| PeekCopy {
            name: scour_ui::path::leaf(&o.path).into(),
            folder: crate::qlens::home_path(&home, scour_ui::path::folder(&o.path)).into(),
            said: said(cat, &o.verdict).into(),
            same: o.verdict == "same",
        })
        .collect();
    let left = total.saturating_sub(lines.len() as u64);
    w.set_peek_copies_head(head(cat, total).into());
    w.set_peek_copies(ModelRc::new(VecModel::from(lines)));
    w.set_peek_copies_more(if left > 0 {
        cat.get(copies::MORE)
            .replace("{n}", &left.to_string())
            .into()
    } else {
        Default::default()
    });
    w.set_word_compare(t(
        cat,
        if read {
            copies::COMPARED
        } else {
            copies::COMPARE
        },
    ));
    w.set_peek_copies_can_compare(!read && total > 0);
}

/// How many other files share the size, said.
fn head(cat: &Catalogue, others: u64) -> String {
    cat.get(copies::head(others))
        .replace("{n}", &others.to_string())
}

/// What a file is to the one previewed, in a word or two.
fn said(cat: &Catalogue, verdict: &str) -> String {
    copies::said(verdict)
        .map(|msgid| cat.get(msgid).into_owned())
        .unwrap_or_default()
}
