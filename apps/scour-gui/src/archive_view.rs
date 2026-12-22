//! A packed file opened as folders, over the preview: the button in its
//! header asks the service for every entry (`Request::Flow` with `archive`),
//! and `scour_ui::archive` builds the interactive tree with selection and extraction.

use std::cell::RefCell;
use std::rc::Rc;

use scour_i18n::Catalogue;
use scour_show::flow::{Block, Flow};
use scour_ui::archive::{Archive, Entry, Row};
use scour_ui::tree::Key;
use slint::platform::Key as K;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::link::{Ask, Link};
use crate::ui::{ArchiveLine, ArchiveWords, MainWindow};
use crate::{State, t};

struct View {
    archive_path: String,
    focus_member: Option<String>,
    tree: Option<Archive>,
    rows: Vec<Row>,
    cut_entries: Option<u64>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn target_archive(path: &str) -> (&str, Option<&str>) {
    match scour_core::path::split_archive_member(path) {
        Some((arch, member)) => (arch, Some(member)),
        None => (path, None),
    }
}

pub(crate) fn showing(archive_path: &str) -> bool {
    VIEW.with(|v| {
        v.borrow()
            .as_ref()
            .is_some_and(|v| v.archive_path == archive_path)
    })
}

pub(crate) fn words(w: &MainWindow, cat: &Catalogue) {
    w.set_archive_words(ArchiveWords {
        reading: t(cat, "Reading archive…"),
        select_all: t(cat, "Select all"),
        clear: t(cat, "Clear selection"),
        extract: t(cat, "Extract…"),
        extract_selected: t(cat, "Extract selected…"),
        extract_one: t(cat, "Extract item"),
        preview_one: t(cat, "Preview item"),
        stop: t(cat, "Stop"),
        open_folder: t(cat, "Open folder"),
    });
}

/// The preview moved to `path`: close an open archive view when moving to a
/// different archive container.
pub(crate) fn follow(w: &MainWindow, path: &str) {
    let (arch, _) = target_archive(path);
    let other = VIEW.with(|v| v.borrow().as_ref().is_some_and(|v| v.archive_path != arch));
    if other {
        close(w);
    }
    if !VIEW.with(|v| v.borrow().is_some()) {
        w.set_peek_opens(false);
    }
}

fn close(w: &MainWindow) {
    VIEW.with(|v| *v.borrow_mut() = None);
    crate::archive_extract::reset_ui(w);
    w.set_peek_archive(false);
    w.set_peek_from_archive(false);
    w.set_archive_loading(false);
    w.set_archive_has_selection(false);
    w.set_archive_all_checked(false);
    w.set_archive_can_extract(false);
    w.set_archive_can_preview(false);
    w.set_archive_lines(ModelRc::default());
    w.set_archive_note(SharedString::new());
}

fn hide_overlay(w: &MainWindow) {
    w.set_peek_archive(false);
}

/// Open `path`'s entries in the folder-explorer tree over the preview.
pub(crate) fn open(w: &MainWindow, link: &Rc<Link>, path: &str) {
    if path.is_empty() {
        return;
    }
    let (arch, member) = target_archive(path);
    if w.get_peek_archive() && showing(arch) {
        return;
    }
    let already_loaded = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        if let Some(view) = v.as_mut().filter(|v| v.archive_path == arch)
            && let Some(tree) = view.tree.as_mut()
        {
            if let Some(m) = member {
                let _ = tree.reveal(m);
                view.rows = tree.rows();
            }
            return true;
        }
        false
    });
    if already_loaded {
        w.set_archive_can_preview(scour_core::path::can_preview_archive_members(arch));
        w.set_archive_loading(false);
        w.set_peek_archive(true);
        draw(w, None);
        return;
    }
    crate::archive_extract::reset_ui(w);
    VIEW.with(|v| {
        *v.borrow_mut() = Some(View {
            archive_path: arch.to_owned(),
            focus_member: member.map(str::to_owned),
            tree: None,
            rows: Vec::new(),
            cut_entries: None,
        });
    });
    w.set_archive_lines(ModelRc::default());
    w.set_archive_note(SharedString::new());
    w.set_archive_cursor(0);
    w.set_archive_has_selection(false);
    w.set_archive_all_checked(false);
    w.set_archive_can_preview(scour_core::path::can_preview_archive_members(arch));
    w.set_archive_loading(true);
    w.set_peek_archive(true);
    crate::archive_extract::probe_extractable(w, arch);
    link.send(Ask::Archive {
        path: arch.to_owned(),
    });
}

fn summary_note(cat: &Catalogue, tree: &Archive, cut_entries: Option<u64>) -> String {
    let mut parts = Vec::new();
    let sel = tree.selected_files();
    if sel > 0 {
        parts.push(t(cat, "{n} selected").replace("{n}", &crate::wording::compact(sel)));
    }
    parts.push(t(cat, "{n} files").replace("{n}", &crate::wording::compact(tree.files())));
    if let Some(cut) = cut_entries {
        parts.push(
            t(cat, "only the first {n} entries").replace("{n}", &crate::wording::compact(cut)),
        );
    }
    parts.join(" · ")
}

/// The service answered for `path`: its entries, or why there are none.
pub(crate) fn heard(w: &MainWindow, cat: &Catalogue, path: &str, outcome: Result<Flow, String>) {
    let updated = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let view = v.as_mut().filter(|v| v.archive_path == path)?;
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
                let mut tree = Archive::new(&entries);
                if let Some(member) = view.focus_member.take()
                    && tree.reveal(&member)
                {
                    tree.toggle_check(&member);
                }
                view.cut_entries = sheet.cut.then_some(entries.len() as u64);
                let note = summary_note(cat, &tree, view.cut_entries);
                view.rows = tree.rows();
                view.tree = Some(tree);
                note
            }
            Err(e) if e.is_empty() => t(cat, "Nothing could be read of it.").to_string(),
            Err(e) => e,
        };
        Some(note)
    });
    if let Some(note) = updated {
        w.set_archive_loading(false);
        w.set_archive_note(note.into());
        draw(w, Some(cat));
    }
}

fn draw(w: &MainWindow, cat: Option<&Catalogue>) {
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        let lines: Vec<ArchiveLine> = view.rows.iter().map(line).collect();
        w.set_archive_lines(ModelRc::new(VecModel::from(lines)));
        if let Some(tree) = view.tree.as_ref() {
            w.set_archive_has_selection(tree.has_selection());
            w.set_archive_all_checked(tree.all_checked());
            if let Some(cat) = cat {
                w.set_archive_note(summary_note(cat, tree, view.cut_entries).into());
            }
        }
        if let Some(i) = view.rows.iter().position(|r| r.cursor) {
            w.set_archive_cursor(i as i32);
        }
    });
}

fn line(r: &Row) -> ArchiveLine {
    ArchiveLine {
        key: r.key.as_str().into(),
        label: r.label.as_str().into(),
        depth: r.depth as i32,
        folder: r.folder,
        open: r.open,
        may_open: r.may_open,
        count: if r.folder {
            crate::wording::compact(r.files)
        } else {
            r.size.clone()
        }
        .into(),
        when: r.when.as_str().into(),
        held: r.cursor,
        checked: r.checked,
        partial: r.partial,
    }
}

fn with_tree(
    w: &MainWindow,
    cat: Option<&Catalogue>,
    change: impl FnOnce(&mut Archive, &[Row]) -> bool,
) -> bool {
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
    draw(w, cat);
    changed
}

pub(crate) fn wire(
    window: &MainWindow,
    state: &Rc<RefCell<State>>,
    link: &Rc<Link>,
    cat: &Rc<RefCell<Rc<Catalogue>>>,
) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        let cat = Rc::clone(cat);
        window.on_archive_open(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_peek_archive() {
                hide_overlay(&w);
                return;
            }
            let path = state.borrow().peek_path.clone();
            if w.get_peek_from_archive() {
                let (arch, _) = target_archive(&path);
                let arch_owned = arch.to_owned();
                crate::peeking::restore_archive_head(&w, &state, &link, &cat.borrow(), &arch_owned);
                open(&w, &link, &arch_owned);
                return;
            }
            open(&w, &link, &path);
        });
    }
    {
        let weak = window.as_weak();
        window.on_archive_toggled(move |key| {
            let Some(w) = weak.upgrade() else { return };
            with_tree(&w, None, |tree, _| {
                tree.cursor = Some(key.to_string());
                tree.toggle(&key)
            });
        });
    }
    {
        let weak = window.as_weak();
        window.on_archive_pressed(move |key| {
            let Some(w) = weak.upgrade() else { return };
            with_tree(&w, None, |tree, _| {
                tree.press(&key);
                true
            });
        });
    }
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_archive_check_toggled(move |key| {
            let Some(w) = weak.upgrade() else { return };
            let c = cat.borrow();
            with_tree(&w, Some(&c), |tree, _| tree.toggle_check(&key));
        });
    }
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_archive_check_all(move || {
            let Some(w) = weak.upgrade() else { return };
            let c = cat.borrow();
            with_tree(&w, Some(&c), |tree, _| {
                if tree.all_checked() {
                    tree.clear_checks();
                } else {
                    tree.select_all();
                }
                true
            });
        });
    }
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_archive_clear_checks(move || {
            let Some(w) = weak.upgrade() else { return };
            let c = cat.borrow();
            with_tree(&w, Some(&c), |tree, _| {
                tree.clear_checks();
                true
            });
        });
    }
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_archive_extract_asked(move || {
            let Some(w) = weak.upgrade() else { return };
            let ask = VIEW.with(|v| {
                let v = v.borrow();
                let view = v.as_ref()?;
                let tree = view.tree.as_ref()?;
                Some((view.archive_path.clone(), tree.selected_targets()))
            });
            if let Some((arch, targets)) = ask {
                crate::archive_extract::start(&w, &cat.borrow(), arch, targets);
            }
        });
    }
    {
        let weak = window.as_weak();
        let cat = Rc::clone(cat);
        window.on_archive_extract_one(move |key| {
            let Some(w) = weak.upgrade() else { return };
            if key.is_empty() {
                return;
            }
            let arch = VIEW.with(|v| v.borrow().as_ref().map(|v| v.archive_path.clone()));
            if let Some(arch) = arch {
                crate::archive_extract::start(&w, &cat.borrow(), arch, vec![key.to_string()]);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        let cat = Rc::clone(cat);
        window.on_archive_preview_one(move |key| {
            let Some(w) = weak.upgrade() else { return };
            if key.is_empty() || !w.get_archive_can_preview() {
                return;
            }
            let target = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                let view = v.as_mut()?;
                if let Some(tree) = view.tree.as_mut() {
                    if view.rows.iter().any(|r| r.key == key.as_str() && r.folder) {
                        return None;
                    }
                    tree.cursor = Some(key.to_string());
                    view.rows = tree.rows();
                }
                Some(scour_core::path::join_archive_member(
                    &view.archive_path,
                    &key,
                ))
            });
            if let Some(virtual_path) = target {
                hide_overlay(&w);
                crate::peeking::preview_member(&w, &state, &link, &cat.borrow(), &virtual_path);
            }
        });
    }
    window.on_archive_extract_stop(crate::archive_extract::stop);
    {
        let weak = window.as_weak();
        window.on_archive_extract_open_dir(move || {
            if let Some(w) = weak.upgrade() {
                crate::archive_extract::open_done_dir(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(state);
        let link = Rc::clone(link);
        let cat = Rc::clone(cat);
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
                with_tree(&w, None, |tree, rows| tree.key(rows, key));
                return true;
            }
            if text == " " && w.get_archive_can_extract() {
                let c = cat.borrow();
                with_tree(&w, Some(&c), |tree, _| {
                    let at = tree.cursor.clone();
                    at.is_some_and(|k| tree.toggle_check(&k))
                });
                return true;
            }
            if is(K::Return) && w.get_archive_can_preview() {
                let leaf_key = VIEW.with(|v| {
                    let v = v.borrow();
                    let view = v.as_ref()?;
                    let at = view.tree.as_ref()?.cursor.as_deref()?;
                    view.rows
                        .iter()
                        .find(|r| r.key == at && !r.folder)
                        .map(|r| scour_core::path::join_archive_member(&view.archive_path, &r.key))
                });
                if let Some(virtual_path) = leaf_key {
                    hide_overlay(&w);
                    crate::peeking::preview_member(&w, &state, &link, &cat.borrow(), &virtual_path);
                    return true;
                }
            }
            if is(K::Return) || text == " " {
                with_tree(&w, None, |tree, _| {
                    let at = tree.cursor.clone();
                    at.is_some_and(|k| tree.toggle(&k))
                });
                return true;
            }
            if is(K::Escape) && w.get_peek_opens() {
                hide_overlay(&w);
                return true;
            }
            false
        });
    }
}
