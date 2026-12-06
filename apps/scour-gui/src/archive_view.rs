//! A packed file opened as folders, over the preview: the button in its
//! header asks the service for every entry (`Request::Flow` with `archive`),
//! and `scour_ui::archive` makes the tree the rail's folders are drawn as.

use std::cell::RefCell;
use std::rc::Rc;

use scour_flow::{Block, Flow};
use scour_i18n::Catalogue;
use scour_ui::archive::{Archive, Entry, Row};
use scour_ui::tree::Key;
use slint::platform::Key as K;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::link::{Ask, Link};
use crate::ui::{MainWindow, TreeLine};
use crate::{State, t};

/// The file whose entries are shown, and what is known of them so far.
struct View {
    path: String,
    /// None while the service reads it.
    tree: Option<Archive>,
    rows: Vec<Row>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

/// The preview moved to `path`: a view of another file is put away, and the
/// button waits for what the service says of this one.
pub(crate) fn follow(w: &MainWindow, path: &str) {
    let other = VIEW.with(|v| v.borrow().as_ref().is_some_and(|v| v.path != path));
    if other {
        close(w);
    }
    if !VIEW.with(|v| v.borrow().is_some()) {
        w.set_peek_opens(false);
    }
}

fn close(w: &MainWindow) {
    VIEW.with(|v| *v.borrow_mut() = None);
    w.set_peek_archive(false);
    w.set_archive_lines(ModelRc::default());
    w.set_archive_note(SharedString::new());
}

/// The service answered for `path`: its entries, or why there are none.
pub(crate) fn heard(w: &MainWindow, cat: &Catalogue, path: &str, outcome: Result<Flow, String>) {
    let note = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let view = v.as_mut().filter(|v| v.path == path)?;
        let note = match outcome {
            Ok(flow) => {
                let Some(sheet) = flow.blocks.into_iter().find_map(|b| match b {
                    Block::Sheet(s) => Some(s),
                    _ => None,
                }) else {
                    return Some(t(cat, "Nothing could be read of it.").to_string());
                };
                let entries: Vec<Entry> = sheet.rows[1.min(sheet.rows.len())..]
                    .iter()
                    .filter_map(|r| {
                        let cell = |i: usize| r.cells.get(i).map(|c| c.text.clone());
                        Some(Entry {
                            path: cell(0)?,
                            size: cell(1).unwrap_or_default(),
                            when: cell(2).unwrap_or_default(),
                            folder: r.cells.first().is_some_and(|c| c.bold),
                        })
                    })
                    .collect();
                let tree = Archive::new(&entries);
                let mut note =
                    t(cat, "{n} files").replace("{n}", &crate::wording::compact(tree.files()));
                if sheet.cut {
                    note.push_str(" · ");
                    note.push_str(
                        &t(cat, "only the first {n} entries")
                            .replace("{n}", &crate::wording::compact(entries.len() as u64)),
                    );
                }
                view.rows = tree.rows();
                view.tree = Some(tree);
                note
            }
            Err(e) if e.is_empty() => t(cat, "Nothing could be read of it.").to_string(),
            Err(e) => e,
        };
        Some(note)
    });
    if let Some(note) = note {
        w.set_archive_note(note.into());
        draw(w);
    }
}

fn draw(w: &MainWindow) {
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        let lines: Vec<TreeLine> = view.rows.iter().map(line).collect();
        w.set_archive_lines(ModelRc::new(VecModel::from(lines)));
        if let Some(i) = view.rows.iter().position(|r| r.cursor) {
            w.set_archive_cursor(i as i32);
        }
    });
}

fn line(r: &Row) -> TreeLine {
    TreeLine {
        key: r.key.as_str().into(),
        label: r.label.as_str().into(),
        depth: r.depth as i32,
        icon: if r.folder { "folder" } else { "file" }.into(),
        open: r.open,
        may_open: r.may_open,
        count: if r.folder {
            crate::wording::compact(r.files)
        } else {
            r.size.clone()
        }
        .into(),
        held: r.cursor,
        out: false,
        cursor: false,
        dim: false,
        when: r.when.as_str().into(),
    }
}

/// Change the tree, then draw it again.
fn with_tree(w: &MainWindow, change: impl FnOnce(&mut Archive, &[Row]) -> bool) -> bool {
    let changed = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let Some(view) = v.as_mut() else { return false };
        let Some(tree) = view.tree.as_mut() else {
            return false;
        };
        let changed = change(tree, &view.rows);
        view.rows = tree.rows();
        changed
    });
    draw(w);
    changed
}

pub(crate) fn wire(window: &MainWindow, state: &Rc<RefCell<State>>, link: &Rc<Link>) {
    // The button: open the view, or put it away.
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        window.on_archive_open(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_peek_archive() {
                close(&w);
                return;
            }
            let path = state.borrow().peek_path.clone();
            if path.is_empty() {
                return;
            }
            VIEW.with(|v| {
                *v.borrow_mut() = Some(View {
                    path: path.clone(),
                    tree: None,
                    rows: Vec::new(),
                })
            });
            w.set_archive_lines(ModelRc::default());
            w.set_archive_note(SharedString::new());
            w.set_archive_cursor(0);
            w.set_peek_archive(true);
            link.send(Ask::Archive { path });
        });
    }
    // The mark: open or close.
    {
        let weak = window.as_weak();
        window.on_archive_toggled(move |key| {
            let Some(w) = weak.upgrade() else { return };
            with_tree(&w, |tree, _| {
                tree.cursor = Some(key.to_string());
                tree.toggle(&key)
            });
        });
    }
    // A line: the cursor to it, and a folder opened or closed.
    {
        let weak = window.as_weak();
        window.on_archive_pressed(move |key| {
            let Some(w) = weak.upgrade() else { return };
            with_tree(&w, |tree, _| {
                tree.press(&key);
                true
            });
        });
    }
    // The keys, while the view has the keyboard: as in the rail's tree.
    {
        let weak = window.as_weak();
        window.on_archive_key(move |text| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            let is = |k: K| text == SharedString::from(k);
            let key = if is(K::UpArrow) {
                Some(Key::Up)
            } else if is(K::DownArrow) {
                Some(Key::Down)
            } else if is(K::RightArrow) {
                Some(Key::Right)
            } else if is(K::LeftArrow) {
                Some(Key::Left)
            } else if is(K::Home) {
                Some(Key::First)
            } else if is(K::End) {
                Some(Key::Last)
            } else {
                None
            };
            if let Some(key) = key {
                with_tree(&w, |tree, rows| tree.key(rows, key));
                return true;
            }
            if is(K::Return) || text == " " {
                with_tree(&w, |tree, _| {
                    let at = tree.cursor.clone();
                    at.is_some_and(|k| tree.toggle(&k))
                });
                return true;
            }
            if is(K::Escape) {
                close(&w);
                return true;
            }
            false
        });
    }
}
