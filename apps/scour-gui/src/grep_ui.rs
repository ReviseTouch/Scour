//! On-demand inline Grep capsule and stream view for the Slint window.

use std::cell::RefCell;
use std::rc::Rc;

use scour_core::{Catalog, EntryId, Hit, SortKey, SourceId};
use scour_i18n::Catalogue;
use scour_proto::{GrepFile, GrepMode, GrepResponse, Request, Response};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::link::{Ask, Link};
use crate::ui::GrepItem;
use crate::{Found, MainWindow, State};

#[derive(Default)]
pub struct GrepUi {
    pub open: bool,
    pub pattern: String,
    pub mode: GrepMode,
    pub exact_case: bool,
    pub binary: bool,
    pub databases: bool,
    pub markup: bool,
    pub generation: u64,
    pub files: Vec<GrepFile>,
    pub next: Option<u32>,
    /// How many files the query lists, and whether that is only as far as
    /// the count went: what a pattern would be read in.
    pub listed: u64,
    pub listed_more: bool,
    /// The file of the stream the preview is on.
    pub selected: i32,
    /// Asked, and not answered yet.
    pub reading: bool,
    /// The field as drawn: caret, capsules, the pill and what `:` offers.
    pub field: crate::grep_field::Field,
}

/// The query listed this many files: the line says how many it would read.
pub fn listed(w: &MainWindow, s: &mut State, cat: &Catalogue, total: u64, more: bool) {
    s.grep.listed = total;
    s.grep.listed_more = more;
    meter(w, s, cat);
}

/// Whether the line has a pattern to read for: in text, a capsule picked and
/// nothing typed in it yet is none.
fn asks(g: &GrepUi) -> bool {
    !g.pattern.is_empty()
        && (g.mode != GrepMode::Text || scour_ui::pattern::looks_for_anything(&g.pattern))
}

/// What the line under the field says at its end: how many files a pattern
/// would be read in, that they are being read, or how many hold it.
fn meter(w: &MainWindow, s: &State, cat: &Catalogue) {
    let g = &s.grep;
    let said = if !g.open {
        String::new()
    } else if !asks(g) {
        let more = if g.listed_more { "+" } else { "" };
        cat.get("{n} files to read")
            .replace("{n}", &format!("{}{more}", crate::grouped(g.listed)))
    } else if g.reading && g.listed == 0 {
        // The count not in yet: how many is not known.
        cat.get("reading…").into_owned()
    } else if g.reading {
        let more = if g.listed_more { "+" } else { "" };
        cat.get("reading {n} files…")
            .replace("{n}", &format!("{}{more}", crate::grouped(g.listed)))
    } else {
        let more = if g.next.is_some() { "+" } else { "" };
        cat.get("in {n} files").replace(
            "{n}",
            &format!("{}{more}", crate::grouped(g.files.len() as u64)),
        )
    };
    w.set_grep_meter(said.into());
    w.set_grep_reading(g.open && g.reading && asks(g));
}

fn home_form(p: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    crate::qlens::home_path(&home, p)
}

pub fn trigger(w: &MainWindow, s: &mut State, link: &Link, cat: &Catalogue, append: bool) {
    crate::grep_field::redraw(w, s, cat);
    if !s.grep.open || !asks(&s.grep) {
        s.grep.generation += 1;
        s.grep.files.clear();
        s.grep.next = None;
        s.grep.reading = false;
        w.set_grep_active(false);
        meter(w, s, cat);
        return;
    }
    s.grep.reading = true;
    meter(w, s, cat);
    s.grep.generation += 1;
    let offset = if append { s.grep.next.unwrap_or(0) } else { 0 };
    if !append {
        s.grep.files.clear();
        s.grep.next = None;
        w.set_grep_summary(cat.get("Scanning matching files…").as_ref().into());
        w.set_grep_more_on(false);
        crate::grep_list::set(w, Vec::new(), false);
        w.set_grep_active(true);
    }
    link.send(Ask::Grep {
        generation: s.grep.generation,
        append,
        request: Request::Grep {
            query: s.query.clone(),
            pattern: s.grep.pattern.clone(),
            mode: s.grep.mode,
            exact_case: s.grep.exact_case,
            binary: s.grep.binary,
            databases: s.grep.databases,
            markup: s.grep.markup,
            sort: SortKey::named(&s.sort).unwrap_or_default(),
            descending: s.descending,
            offset,
            top: 50,
            hits: 5,
            read_budget: 256 << 20,
            // The service's bound: its settings say how large a file is read.
            max_size: 0,
            timeout_ms: 6_000,
            rate_mib: 0,
        },
    });
}

/// The reading refused, the service saying why: it is not being read any
/// more, and the line says so rather than "reading…" for good.
pub fn refused(w: &MainWindow, s: &mut State, cat: &Catalogue, generation: u64, why: &str) {
    if generation != s.grep.generation {
        return;
    }
    s.grep.reading = false;
    meter(w, s, cat);
    w.set_grep_summary(why.into());
}

pub fn answered(
    w: &MainWindow,
    s: &mut State,
    link: &Link,
    cat: &Catalogue,
    generation: u64,
    append: bool,
    reply: Response,
) {
    if generation != s.grep.generation || !s.grep.open || !asks(&s.grep) {
        return;
    }
    let Response::Grep(GrepResponse {
        files,
        scanned,
        read,
        binary,
        too_big,
        unreadable,
        header_only,
        no_reader,
        locked,
        offline,
        no_text,
        broken,
        next,
        took_us,
        ..
    }) = reply
    else {
        // Refused, or another answer: nothing is being read any more.
        s.grep.reading = false;
        meter(w, s, cat);
        return;
    };
    if append {
        s.grep.files.extend(files);
    } else {
        s.grep.files = files;
    }
    s.grep.next = next;
    s.grep.reading = false;
    meter(w, s, cat);

    let mut summary = cat
        .get("{f} files · {s} scanned · {b} read")
        .replace("{f}", &crate::grouped(s.grep.files.len() as u64))
        .replace("{s}", &crate::grouped(scanned))
        .replace(
            "{b}",
            &scour_ui::format::compact_bytes(read, crate::marks().1),
        );
    summary.push_str(&format!(" · {:.1} ms", took_us as f64 / 1000.0));
    for (n, msgid) in [
        (binary, "{n} binary skipped"),
        (too_big, "{n} too large"),
        (header_only, "{n} media skipped"),
        (no_reader, "{n} documents not read"),
        (locked, "{n} locked"),
        (offline, "{n} not downloaded"),
        (no_text, "{n} without text"),
        (broken, "{n} would not open"),
    ] {
        if n > 0 {
            summary.push_str("  ·  ");
            summary.push_str(&cat.get(msgid).replace("{n}", &crate::grouped(n)));
        }
    }
    if unreadable > 0 {
        summary.push_str(&format!(
            "  ·  {} {}",
            crate::grouped(unreadable),
            cat.get("unreadable")
        ));
    }
    w.set_grep_summary(summary.into());
    w.set_grep_more_on(next.is_some());

    let heads = w.get_heads();
    let cols: Vec<&'static scour_ui::Column> = (0..heads.row_count())
        .filter_map(|i| scour_ui::column(heads.row_data(i)?.id.as_str()))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let frozen_note = cat
        .get("this volume does not record reads (mounted noatime)")
        .into_owned();

    let mut items = Vec::new();
    for (fi, gf) in s.grep.files.iter().enumerate() {
        let name = scour_ui::path::leaf(&gf.path).to_owned();
        let dir = home_form(scour_ui::path::folder(&gf.path));
        let count = format!("{}{}", gf.hits.len(), if gf.more { "+" } else { "" });
        let hit = Hit {
            id: EntryId::path_hash(SourceId(0), &gf.path),
            path: gf.path.clone(),
            is_dir: false,
            kind: gf.kind,
            meta: gf.meta,
            under: None,
            found: Vec::new(),
            twins: 0,
        };
        let kind_word = cat.get(gf.kind.msgid());
        let row = crate::rows::row_of(
            &hit,
            &[],
            &crate::rows::Shape {
                columns: &cols,
                mounts: &s.mounts,
                kind: &kind_word,
                frozen_note: &frozen_note,
                twins_note: "",
                now,
                system_icons: false,
            },
            false,
        );
        items.push(GrepItem {
            header: true,
            file_idx: fi as i32,
            cells: row.cells,
            ktoken: row.ktoken,
            tint: row.tint,
            ext: row.ext,
            name: name.into(),
            dir: dir.into(),
            count: count.into(),
            line: slint::SharedString::new(),
            pre: slint::SharedString::new(),
            hit: slint::SharedString::new(),
            mid: slint::SharedString::new(),
            hit2: slint::SharedString::new(),
            mid2: slint::SharedString::new(),
            hit3: slint::SharedString::new(),
            post: slint::SharedString::new(),
        });
        for h in &gf.hits {
            let [pre, hit, mid, hit2, mid2, hit3, post] =
                crate::rows::line_parts(&h.text, h.at, &h.marks, 44);
            let line = h
                .line
                .map_or_else(|| format!("@{}", h.offset), |l| l.to_string());
            items.push(GrepItem {
                header: false,
                file_idx: fi as i32,
                cells: ModelRc::default(),
                ktoken: slint::SharedString::new(),
                tint: slint::Brush::default(),
                ext: slint::SharedString::new(),
                name: slint::SharedString::new(),
                dir: slint::SharedString::new(),
                count: slint::SharedString::new(),
                line: line.into(),
                pre: pre.into(),
                hit: hit.into(),
                mid: mid.into(),
                hit2: hit2.into(),
                mid2: mid2.into(),
                hit3: hit3.into(),
                post: post.into(),
            });
        }
    }
    w.set_grep_empty(if s.grep.files.is_empty() {
        cat.get("No files held that pattern in the scanned batch.")
            .as_ref()
            .into()
    } else {
        slint::SharedString::new()
    });
    crate::grep_list::set(w, items, append);
    w.set_grep_active(true);
    // A new stream opens on its first file, so the preview shows what was
    // found at once; more of the same stream leaves where the reader is.
    if !append {
        s.grep.selected = -1;
        w.set_grep_sel(-1);
        if w.get_peeking() && !s.grep.files.is_empty() {
            select(w, s, link, cat, 0);
        }
    }
}

/// A file of the stream is the one looked at: the preview opens on it, with
/// the lines that held the pattern, marked.
pub fn select(w: &MainWindow, s: &mut State, link: &Link, cat: &Catalogue, fi: i32) {
    let Some(gf) = s.grep.files.get(fi.max(0) as usize).cloned() else {
        return;
    };
    s.grep.selected = fi;
    w.set_grep_sel(fi);
    crate::grep_list::reveal(w, fi);
    s.peek_path = gf.path.clone();
    crate::archive_view::follow(w, &gf.path);
    w.set_peeking(true);
    // The heading the list's rows get, path and buttons with it: written here
    // only the name came, under it an empty band and a lone "⋯".
    crate::peeking::head_of(w, cat, &gf.path, false, "");
    let found: Vec<Found> = gf
        .hits
        .iter()
        .map(|h| {
            let [pre, hit, mid, hit2, mid2, hit3, post] =
                crate::rows::line_parts(&h.text, h.at, &h.marks, 44);
            Found {
                line: h
                    .line
                    .map_or_else(|| format!("@{}", h.offset), |l| l.to_string())
                    .into(),
                pre: pre.into(),
                hit: hit.into(),
                mid: mid.into(),
                hit2: hit2.into(),
                mid2: mid2.into(),
                hit3: hit3.into(),
                post: post.into(),
            }
        })
        .collect();
    w.set_peek_found(ModelRc::new(VecModel::from(found)));
    // Around the first find, which a file large enough to matter holds far
    // past its head; every find goes on the rail beside the text.
    crate::peeking::finds(
        gf.hits
            .iter()
            .map(|h| (h.line, Some(h.offset), h.text_len))
            .collect(),
    );
    let first = gf.hits.first();
    link.send(Ask::Peek {
        path: gf.path.clone(),
        at: first.map(|h| h.offset),
        line: first.and_then(|h| h.line),
    });
    link.send(Ask::PeekFacts { path: gf.path });
}

pub fn wire(
    window: &MainWindow,
    state: &Rc<RefCell<State>>,
    link: &Rc<Link>,
    cat: &Rc<RefCell<Rc<Catalogue>>>,
) {
    crate::grep_field::wire(window, state, link, cat);
    {
        let weak = window.as_weak();
        window.on_grep_moved(move || {
            if let Some(w) = weak.upgrade() {
                crate::grep_list::place(&w);
            }
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            let open = {
                let mut s = state.borrow_mut();
                s.grep.open = !s.grep.open;
                s.grep.open
            };
            w.set_grep_open(open);
            if open {
                w.set_grep_focus_ask(w.get_grep_focus_ask() + 1);
            } else {
                w.invoke_focus_query();
            }
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_edited(move |txt| {
            let Some(w) = weak.upgrade() else { return };
            state.borrow_mut().grep.pattern = txt.to_string();
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_mode_picked(move |m| {
            let Some(w) = weak.upgrade() else { return };
            {
                let mut s = state.borrow_mut();
                s.grep.mode = match m.as_str() {
                    "regex" => GrepMode::Regex,
                    "hex" => GrepMode::Hex,
                    _ => GrepMode::Text,
                };
            }
            w.set_grep_mode(m);
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_case_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            let exact = {
                let mut s = state.borrow_mut();
                s.grep.exact_case = !s.grep.exact_case;
                s.grep.exact_case
            };
            w.set_grep_case(exact);
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_bin_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            let bin = {
                let mut s = state.borrow_mut();
                s.grep.binary = !s.grep.binary;
                s.grep.binary
            };
            w.set_grep_binary(bin);
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_db_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            let db = {
                let mut s = state.borrow_mut();
                s.grep.databases = !s.grep.databases;
                s.grep.databases
            };
            w.set_grep_databases(db);
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_markup_toggled(move || {
            let Some(w) = weak.upgrade() else { return };
            let on = {
                let mut s = state.borrow_mut();
                s.grep.markup = !s.grep.markup;
                s.grep.markup
            };
            w.set_grep_markup(on);
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), false);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_more(move || {
            let Some(w) = weak.upgrade() else { return };
            trigger(&w, &mut state.borrow_mut(), &link, &cat.borrow(), true);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        window.on_grep_clicked(move |fi| {
            let Some(w) = weak.upgrade() else { return };
            select(&w, &mut state.borrow_mut(), &link, &cat.borrow(), fi);
        });
    }
    {
        let (weak, state, link, cat) = (
            window.as_weak(),
            Rc::clone(state),
            Rc::clone(link),
            Rc::clone(cat),
        );
        // ↑ and ↓ walk the stream's files while it is the list: the preview
        // follows, as it does down the ordinary list.
        window.on_grep_step(move |by| {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let last = st.grep.files.len() as i32 - 1;
            if last < 0 {
                return;
            }
            let next = (st.grep.selected + by).clamp(0, last);
            select(&w, &mut st, &link, &cat.borrow(), next);
        });
    }
    {
        let (weak, state, cat) = (window.as_weak(), Rc::clone(state), Rc::clone(cat));
        window.on_grep_opened(move |fi| {
            let found = state
                .borrow()
                .grep
                .files
                .get(fi.max(0) as usize)
                .map(|f| (f.path.clone(), f.meta.mode));
            let Some((p, mode)) = found else { return };
            let runs = scour_core::runs_when_opened(scour_ui::path::leaf(&p), mode);
            if runs {
                scour_openers::reveal(&[
                    crate::archive_extract::disk_container_path(&p).as_path()
                ]);
                if let Some(w) = weak.upgrade() {
                    let name = scour_ui::path::leaf(&p);
                    crate::told(
                        &w,
                        crate::t(
                            &cat.borrow(),
                            "{name} is a program: shown in its folder, not run",
                        )
                        .replace("{name}", name)
                        .into(),
                    );
                }
            } else {
                crate::open(&p);
            }
        });
    }
}
