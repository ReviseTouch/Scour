//! The rail's folder tree in the window: `scour_ui::tree` asked, answered and
//! drawn. The page does the same in `058-tree.js`.

use std::cell::RefCell;
use std::rc::Rc;

use scour_proto::Response;
use scour_ui::lens;
use scour_ui::tree::{self, How, Key, Kid, Row, Top, Tree};
use slint::platform::Key as K;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::link::{Ask, Link};
use crate::qwire::{QueryBar, home};
use crate::ui::TreeLine;
use crate::{MainWindow, State};

/// The tree, its tops, and the lines last drawn: a pressed key is found
/// among them, and the arrows walk them.
#[derive(Debug, Default)]
pub struct Folders {
    pub tree: Tree,
    tops: Vec<Top>,
    rows: Vec<Row>,
}

/// The numbers on the switch's corners: what each side wrote into the query.
pub fn badges(w: &MainWindow) {
    let (filters, places) = tree::switch_counts(&w.get_query());
    let say = |n: usize| -> SharedString {
        if n == 0 {
            SharedString::new()
        } else {
            n.to_string().into()
        }
    };
    w.set_rail_badge_filters(say(filters));
    w.set_rail_badge_folders(say(places));
}

/// The rail is out and showing the tree: nothing is asked for one not seen.
fn shown(w: &MainWindow) -> bool {
    w.get_rail_shown() && w.get_rail_view() == "folders"
}

/// Ask for what the tree still lacks, and draw it.
pub fn draw(w: &MainWindow, qb: &mut QueryBar, link: &Link) {
    if !shown(w) {
        return;
    }
    let text = w.get_query().to_string();
    let hm = home();
    let tiles = crate::qplace::tiles(&qb.disks, &qb.sources);
    let f = &mut qb.folders;
    f.tops = tree::tops(&tiles, &hm);
    let scope = lens::scope(&text, &hm);
    let counted = tree::counted_by(&text);
    f.tree.reveal(&f.tops, &scope);
    for path in f.tree.wanted(&f.tops) {
        link.send(Ask::Tree {
            path,
            counted: None,
        });
    }
    for path in f.tree.to_weigh(&f.tops, &counted) {
        link.send(Ask::Tree {
            path,
            counted: Some(counted.clone()),
        });
    }
    f.rows = f.tree.rows(&f.tops, &scope, &counted);
    let lines: Vec<TreeLine> = f.rows.iter().map(line).collect();
    w.set_tree_lines(ModelRc::new(VecModel::from(lines)));
}

fn line(r: &Row) -> TreeLine {
    TreeLine {
        key: r.key.as_str().into(),
        label: r.label.as_str().into(),
        depth: r.depth as i32,
        icon: r.icon.into(),
        open: r.open,
        may_open: r.may_open,
        count: r
            .count
            .map(crate::wording::compact)
            .unwrap_or_default()
            .into(),
        held: r.held,
        out: r.out,
        cursor: r.cursor,
        dim: r.count == Some(0),
        when: SharedString::new(),
    }
}

/// A listing or a count came back.
pub fn heard(qb: &mut QueryBar, path: &str, counted: Option<String>, reply: Response) {
    let tree = &mut qb.folders.tree;
    match (counted, reply) {
        (None, Response::Search(res)) => {
            let kids = res
                .hits
                .into_iter()
                .filter(|h| h.is_dir)
                .map(|h| Kid {
                    name: h
                        .path
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(&h.path)
                        .to_string(),
                    files: h.under.map_or(0, |u| u.files),
                    path: h.path,
                })
                .collect();
            tree.heard(path, kids);
        }
        (Some(q), Response::Usage(u)) => {
            let children: Vec<(String, u64)> = u
                .children
                .iter()
                .map(|c| (c.path.clone(), c.files))
                .collect();
            tree.weighed(&q, path, u.root.files, &children);
        }
        // Refused: drawn as holding no folders rather than asked forever.
        (None, _) => tree.heard(path, Vec::new()),
        (Some(_), _) => {}
    }
}

/// Bring the cursor's line into sight.
fn show_cursor(w: &MainWindow, f: &Folders) {
    if let Some(i) = f.rows.iter().position(|r| r.cursor) {
        w.invoke_tree_show(i as i32);
    }
}

pub(crate) fn wire(window: &MainWindow, state: &Rc<RefCell<State>>, link: &Rc<Link>) {
    // The mark: open or close, nothing written.
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        window.on_tree_toggled(move |key| {
            let Some(w) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.qb.folders.tree.toggle(&key);
            s.qb.folders.tree.cursor = Some(key.to_string());
            draw(&w, &mut s.qb, &link);
        });
    }
    // A line: written into the query's place group, and a closed folder
    // opened, so its folders are there to go on to.
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        window.on_tree_pressed(move |key, how| {
            let Some(w) = weak.upgrade() else { return };
            let how = match how.as_str() {
                "also" => How::Also,
                "out" => How::Out,
                _ => How::Only,
            };
            press(&w, &state, &key, how);
        });
    }
    // The keys, while the tree has the keyboard.
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        window.on_tree_key(move |text, held| {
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
                let mut s = state.borrow_mut();
                let rows = s.qb.folders.rows.clone();
                s.qb.folders.tree.key(&rows, key);
                draw(&w, &mut s.qb, &link);
                show_cursor(&w, &s.qb.folders);
                return true;
            }
            if is(K::Return) {
                let cursor = state.borrow().qb.folders.tree.cursor.clone();
                if let Some(key) = cursor {
                    press(&w, &state, &key, How::Only);
                }
                return true;
            }
            if is(K::Escape) {
                w.invoke_focus_query();
                return true;
            }
            // A letter goes back to the query, after what is there.
            let typed = text.chars().next().is_some_and(|c| {
                !held && !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&c)
            });
            if typed {
                let q = w.get_query().to_string();
                let gap = if q.is_empty() || q.ends_with(char::is_whitespace) {
                    ""
                } else {
                    " "
                };
                let next = format!("{q}{gap}{text}");
                let caret = next.len();
                crate::qwire::write(&w, &state, next, caret);
                w.invoke_focus_query();
                return true;
            }
            false
        });
    }
}

fn press(w: &MainWindow, state: &Rc<RefCell<State>>, key: &str, how: How) {
    let (path, opens) = {
        let mut s = state.borrow_mut();
        let f = &mut s.qb.folders;
        let Some(r) = f.rows.iter().find(|r| r.key == key) else {
            return;
        };
        let found = (r.path.clone(), how == How::Only && r.may_open && !r.open);
        f.tree.cursor = Some(key.to_string());
        found
    };
    if opens {
        state.borrow_mut().qb.folders.tree.toggle(key);
    }
    let (text, caret) = tree::press(&w.get_query(), &home(), &path, how);
    // Writing the query draws the tree again, through `qwire::draw`.
    crate::qwire::write(w, state, text, caret);
}
