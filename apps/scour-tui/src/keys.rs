//! One table: what every key does, in both modes.
//!
//! The help screen is drawn from [`MAP`], so documentation cannot drift from
//! behaviour. A mode never changes what a key means — `Enter`, `Tab`, the
//! arrows, `Ctrl` and the mouse are the same in both — only where letters go.

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::app::{App, Mode, Panel, Spot, Want};
use crate::link::Deed;

/// Every key, and what it does. The help screen is drawn from it.
pub const MAP: &[(&str, &str)] = &[
    ("type", "search"),
    ("↑ ↓ · PgUp PgDn · Home End", "move through the list"),
    ("Enter", "open · or show the similar files a search offers"),
    ("Shift+Enter", "open the folder"),
    ("Insert · Ctrl+Space", "pick · Shift+↑↓ for a run"),
    ("click the ✓ column", "pick that row"),
    ("Ctrl+A", "pick nothing"),
    (
        "Ctrl+Y · Ctrl+O",
        "copy the picked paths · open their folders",
    ),
    ("Ctrl+← →", "sort by the next column · or click a heading"),
    ("Ctrl+↑ ↓", "reverse the order"),
    ("Tab", "the rail, and back"),
    ("Ctrl+P · Ctrl+F", "folder explorer · filter & fuzzy lens"),
    ("!", "Exclude this term"),
    (
        "← →",
        "in the time panel: ← → move the newer end, Shift the older",
    ),
    (
        "Tab",
        "in the type panel: Tab goes between kinds and extensions",
    ),
    ("Ctrl+G", "search inside matching files (grep)"),
    ("F9", "My files, or the whole system"),
    (
        "Alt+← →",
        "in the content field: choose a piece · ~ ! Del change it",
    ),
    ("Ctrl+K", "what is skipped"),
    ("Ctrl+L", "language"),
    ("Ctrl+D", "disks"),
    ("Ctrl+B", "the key that opens Scour"),
    ("Ctrl+U", "which face to run"),
    ("Ctrl+E", "write the result as a spreadsheet"),
    ("F2 · Ctrl+R", "the report, and back"),
    ("F3", "the head of the file, without opening it"),
    (
        "in the report",
        "↑↓ a folder · Enter into it · Backspace out",
    ),
    ("F1", "this · or press `keys` on the counter line"),
    ("Esc", "clear the query, then move mode"),
    ("j k · g G · d u", "move, in move mode"),
    ("i · /", "back to typing"),
    ("Ctrl+C · Ctrl+Q", "leave"),
];

/// What a key does. Returns what to ask the service for, if anything.
pub fn press(app: &mut App, key: KeyEvent) -> Want {
    // Windows sends a key twice, down and up: acting on both types it twice.
    if key.kind == KeyEventKind::Release {
        return Want::Nothing;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    // Caps Lock turns Ctrl+V into Ctrl+`V`, and every shortcut here is written
    // in lower case: with Caps Lock on, pasting did nothing.
    let key = match key.code {
        KeyCode::Char(c) if ctrl && !shift && c.is_ascii_uppercase() => KeyEvent {
            code: KeyCode::Char(c.to_ascii_lowercase()),
            ..key
        },
        _ => key,
    };
    let page = app.room.max(1) as isize;

    // The help is a panel over everything, and any key at all closes it.
    if app.helping {
        app.helping = false;
        app.dirty = true;
        return Want::Nothing;
    }

    // The one panel that listens to letters: elsewhere the query keeps typing
    // while a panel is open. `Space` is a letter here, so this branch comes
    // before the one that reads it as a press.
    if app.panel == Panel::Ask && app.ask_typing {
        match key.code {
            KeyCode::Esc => {
                app.ask_typing = false;
                // A folder being typed in the settings goes back to them.
                if app.settings && app.pending.as_ref().is_some_and(|(w, _)| w == "folder") {
                    app.pending = None;
                    return app.open_settings(Panel::Later);
                }
                app.pending = None;
                app.show(Panel::Ask);
                return Want::Nothing;
            }
            KeyCode::Backspace => {
                app.ask_text.pop();
                app.dirty = true;
                return Want::Nothing;
            }
            KeyCode::Char(c) if !ctrl => {
                app.ask_text.push(c);
                app.dirty = true;
                return Want::Nothing;
            }
            _ => {}
        }
    }

    // The other panel that listens to letters: what is typed into it is a key
    // combination, not a query. `Esc` and the arrows are left to the branch
    // below, which every panel shares.
    if app.panel == Panel::Key && app.key_can {
        match key.code {
            KeyCode::Backspace => {
                app.key_typed.pop();
                app.dirty = true;
                return Want::Nothing;
            }
            KeyCode::Delete => return app.drop_key(),
            // `x` only on an empty line: `ctrl+x` has to be typeable.
            KeyCode::Char('x') if !ctrl && app.key_typed.is_empty() => return app.drop_key(),
            KeyCode::Char(c) if !ctrl => {
                app.key_typed.push(c);
                app.dirty = true;
                return Want::Nothing;
            }
            _ => {}
        }
    }

    // The settings: a screen of sections. Tab moves between them, Escape
    // leaves — from the key or the faces, back to the first section first.
    if app.settings {
        match key.code {
            KeyCode::Esc if matches!(app.panel, Panel::Key | Panel::Faces) => {
                return app.open_settings(Panel::General);
            }
            KeyCode::Esc | KeyCode::F(5) => {
                app.close_settings();
                return Want::Nothing;
            }
            KeyCode::Tab => return settings_opened(app, 1),
            KeyCode::BackTab => return settings_opened(app, -1),
            KeyCode::Left if app.panel == Panel::General => return app.general_side(-1),
            KeyCode::Right if app.panel == Panel::General => return app.general_side(1),
            KeyCode::Left if app.panel == Panel::Searching => return app.searching_side(-1),
            KeyCode::Right if app.panel == Panel::Searching => return app.searching_side(1),
            KeyCode::Left if app.panel == Panel::Later => return app.later_side(-1, false),
            KeyCode::Right if app.panel == Panel::Later => return app.later_side(1, false),
            _ => {}
        }
    }

    // A panel takes the arrows and `Enter`; the query still types under it.
    if app.panel == Panel::Lens {
        if let Some(want) = app.filter_key(key.code, key.modifiers) {
            return want;
        }
        match key.code {
            KeyCode::Right | KeyCode::Tab => return app.lens_press(true),
            KeyCode::Left | KeyCode::Backspace if app.v2.place_mode => return app.lens_climb_up(),
            KeyCode::Char('!') if !ctrl && app.v2.place_mode => {
                app.panel_at = app.place_line(1);
                return app.lens_press(false);
            }
            KeyCode::Char('o') if !ctrl && app.v2.place_mode => {
                app.panel_at = app.place_line(2);
                return app.lens_press(false);
            }
            // An answer's letter, while the cursor is on that disk's answers.
            KeyCode::Char(c) if !ctrl && app.v2.place_mode => {
                if let Some(want) = app.disk_key(c) {
                    return want;
                }
            }
            _ => {}
        }
    }
    if app.panel != Panel::None {
        match key.code {
            KeyCode::Esc => {
                app.show(app.panel);
                return Want::Nothing;
            }
            KeyCode::Up => {
                app.panel_walk(-1);
                return Want::Nothing;
            }
            KeyCode::Down => {
                app.panel_walk(1);
                return Want::Nothing;
            }
            // Along the menu's strip; elsewhere the caret in the query.
            KeyCode::Left if app.panel_side(-1) => return Want::Nothing,
            KeyCode::Right if app.panel_side(1) => return Want::Nothing,
            KeyCode::Enter | KeyCode::Char(' ') => return panel_press(app),
            _ => {}
        }
    }

    // In the report the arrows walk the weighed folders, `Enter` goes into one.
    if app.reporting && app.panel == Panel::None {
        match key.code {
            KeyCode::Up => {
                app.weigh_walk(-1);
                return Want::Nothing;
            }
            KeyCode::Down => {
                app.weigh_walk(1);
                return Want::Nothing;
            }
            KeyCode::Enter => return app.weigh_into(),
            KeyCode::Backspace | KeyCode::Left => return app.weigh_up(),
            _ => {}
        }
    }

    // The content field's `:` menu and a capsule chosen from the keyboard
    // take their keys before anything else reads them.
    if app.v2.grep_open && app.panel == Panel::None && app.mode == Mode::Search {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if app.grep_menu().is_some() {
            match key.code {
                KeyCode::Up => {
                    app.grep_menu_walk(-1);
                    return Want::Nothing;
                }
                KeyCode::Down => {
                    app.grep_menu_walk(1);
                    return Want::Nothing;
                }
                KeyCode::Enter | KeyCode::Tab => return app.grep_menu_choose(None),
                KeyCode::Esc => {
                    app.grep_menu_close();
                    return Want::Nothing;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Left if alt => {
                app.grep_choose(-1);
                return Want::Nothing;
            }
            KeyCode::Right if alt => {
                app.grep_choose(1);
                return Want::Nothing;
            }
            _ => {}
        }
        if let Some(pill) = app.v2.grep_pill.filter(|p| p.by_key) {
            match key.code {
                KeyCode::Delete => return app.grep_deed(crate::v2::Deed::Remove),
                KeyCode::Char('!') => return app.grep_deed(crate::v2::Deed::Not),
                KeyCode::Char('~') => return app.grep_deed(crate::v2::Deed::Similar),
                KeyCode::Enter => {
                    app.grep_into(pill.piece);
                    return Want::Nothing;
                }
                KeyCode::Esc => {
                    app.v2.grep_pill = None;
                    app.dirty = true;
                    return Want::Nothing;
                }
                _ => app.v2.grep_pill = None,
            }
        }
    }

    // The keys that mean the same in both modes, first: nothing shadows them.
    match key.code {
        KeyCode::Char('c' | 'q') if ctrl => {
            app.leaving = true;
            return Want::Leave;
        }
        KeyCode::Char('a') if ctrl => {
            app.unpick();
            return Want::Nothing;
        }
        // Picking has to work while typing, where `Space` alone is a space.
        KeyCode::Char(' ') if ctrl => return app.pick(),
        KeyCode::Insert => return app.pick(),
        // The report, on the key the window uses for it.
        KeyCode::F(2) => return app.report(),
        // The head of a file, on the key file managers have long used for it.
        KeyCode::F(3) => return app.peek(),
        KeyCode::Char('r') if ctrl => return app.report(),
        // The row's menu, without leaving the query line. Not `Ctrl+M`, which
        // *is* carriage return and reaches this as `Enter`.
        KeyCode::F(4) => {
            app.open_menu();
            return Want::Nothing;
        }
        KeyCode::F(1) => {
            app.helping = true;
            app.dirty = true;
            return Want::Nothing;
        }
        KeyCode::F(9) => return app.reach_to(!app.own_only),
        // The settings, on the key nothing else here uses; the old keys open
        // them on their own section.
        KeyCode::F(5) => return app.open_settings(Panel::General),
        // A `content:` query's reading: on from where it stopped, and again.
        KeyCode::F(6) if app.v2.grep_open && app.v2.grep_next.is_some() => {
            return app.dispatch_grep(true);
        }
        KeyCode::F(8) if app.v2.grep_open => {
            app.v2.grep_mode = match app.v2.grep_mode {
                scour_proto::GrepMode::Text => scour_proto::GrepMode::Regex,
                scour_proto::GrepMode::Regex => scour_proto::GrepMode::Hex,
                scour_proto::GrepMode::Hex => scour_proto::GrepMode::Text,
            };
            return app.dispatch_grep(false);
        }
        KeyCode::F(6) | KeyCode::F(7) if app.reading.is_some() => {
            return Want::Reread(key.code == KeyCode::F(7));
        }
        KeyCode::Char('p') if ctrl => return app.open_place_lens(),
        KeyCode::Char('f') if ctrl => return app.open_context_lens(),
        KeyCode::Char('g') if ctrl => return app.toggle_grep(),
        // Asked when it opens: this panel is the only thing changing them.
        KeyCode::Char('k') if ctrl => return app.open_settings(Panel::Rules),
        KeyCode::Char('l') if ctrl => return app.open_settings(Panel::General),
        KeyCode::Char('d') if ctrl => return app.open_settings(Panel::Disks),
        KeyCode::Char('b') if ctrl => {
            app.open_settings(Panel::General);
            app.show(Panel::Key);
            // Asked when it opens, like the skip list: the desktop can have
            // been changed from its own settings since the last look.
            return match app.panel {
                Panel::Key => Want::Hotkey(Deed::Read),
                _ => Want::Nothing,
            };
        }
        KeyCode::Char('t') if ctrl => return app.open_settings(Panel::Columns),
        KeyCode::Char('u') if ctrl => {
            app.open_settings(Panel::General);
            app.show(Panel::Faces);
            return Want::Nothing;
        }
        KeyCode::Char('e') if ctrl => return app.write_sheet(),
        // `Ctrl+V` is usually the terminal's own, but terminals that keep it
        // never deliver it, so the clipboard is read directly here too.
        KeyCode::Char('v') if ctrl => {
            return match paste() {
                Some(text) => pasted(app, &text),
                None => {
                    app.note = "nothing to paste".into();
                    app.dirty = true;
                    Want::Nothing
                }
            };
        }
        // Two of the three selection deeds; clearing is `Ctrl+A` above.
        KeyCode::Char('y') if ctrl => return app.deed(0),
        KeyCode::Char('o') if ctrl => return app.deed(1),
        // Sorting takes `Ctrl`: the bare arrows move and always will.
        KeyCode::Left if ctrl => return app.resort(-1),
        KeyCode::Right if ctrl => return app.resort(1),
        KeyCode::Up | KeyCode::Down if ctrl => return app.flip(),
        KeyCode::Up if shift => {
            let to = app.cursor.saturating_sub(1);
            return app.pick_to(to);
        }
        KeyCode::Down if shift => {
            let to = app.cursor + 1;
            return app.pick_to(to);
        }
        // `Tab` decides where the arrows go, and the footer says which.
        KeyCode::Tab | KeyCode::BackTab => {
            app.in_rail = !app.in_rail && app.rail;
            app.dirty = true;
            return Want::Nothing;
        }
        // Under `app:` the rows are there, only not drawn: no key walks into
        // them, and Enter opens nothing of them.
        KeyCode::Down
        | KeyCode::Up
        | KeyCode::PageDown
        | KeyCode::PageUp
        | KeyCode::Home
        | KeyCode::End
            if !app.in_rail && app.apps.alone && app.apps.sel.is_none() =>
        {
            return Want::Nothing;
        }
        KeyCode::PageDown | KeyCode::PageUp | KeyCode::Home | KeyCode::End
            if !app.in_rail && app.apps.alone =>
        {
            return Want::Nothing;
        }
        // The applications above the rows have the arrows first.
        KeyCode::Down if !app.in_rail && app.apps.sel.is_some() => return app.apps_walk(1),
        KeyCode::Up if !app.in_rail && app.apps.sel.is_some() => return app.apps_walk(-1),
        KeyCode::Up if !app.in_rail && app.apps_from_rows() => return Want::Nothing,
        KeyCode::Up if app.in_rail => {
            app.rail_walk(-1);
            return Want::Nothing;
        }
        KeyCode::Down if app.in_rail => {
            app.rail_walk(1);
            return Want::Nothing;
        }
        KeyCode::Up => {
            let want = app.walk(-1);
            return follow_peek(app, want);
        }
        KeyCode::Down => {
            let want = app.walk(1);
            return follow_peek(app, want);
        }
        KeyCode::PageUp => return app.walk(-page),
        KeyCode::PageDown => return app.walk(page),
        KeyCode::Home => return app.go(0),
        KeyCode::End => return app.go(usize::MAX),
        // One key, two places: the cursor says which, as with the arrows.
        KeyCode::Enter if app.in_rail => return app.rail_press(),
        // `Shift`: where it lives, as for a row.
        KeyCode::Enter if app.apps.sel.is_some() => return app.apps_start(shift),
        KeyCode::Enter if !app.in_rail && app.apps.alone => return Want::Nothing,
        // Nothing of one's own, and something in the whole system: Enter shows it.
        KeyCode::Enter if app.elsewhere.is_some() && app.pages.total() == 0 => {
            return app.reach_to(false);
        }
        // Nothing to open, and something nearly found: Enter shows it.
        KeyCode::Enter if app.similar.is_some() && app.pages.total() == 0 => {
            return app.show_similar();
        }
        KeyCode::Enter => return open(app, shift),
        _ => {}
    }

    if app.v2.grep_open {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('c') if alt => {
                app.v2.grep_exact = !app.v2.grep_exact;
                return app.dispatch_grep(false);
            }
            KeyCode::Char('b') if alt => {
                app.v2.grep_binary = !app.v2.grep_binary;
                return app.dispatch_grep(false);
            }
            KeyCode::Char('d') if alt => {
                app.v2.grep_databases = !app.v2.grep_databases;
                return app.dispatch_grep(false);
            }
            KeyCode::Char('m') if alt => {
                app.v2.grep_markup = !app.v2.grep_markup;
                return app.dispatch_grep(false);
            }
            KeyCode::Esc => return app.toggle_grep(),
            KeyCode::Backspace if app.mode == Mode::Search => return app.grep_rub(false),
            KeyCode::Delete if app.mode == Mode::Search => return app.grep_rub(true),
            KeyCode::Left if app.mode == Mode::Search => {
                app.grep_step(-1);
                return Want::Nothing;
            }
            KeyCode::Right if app.mode == Mode::Search => {
                app.grep_step(1);
                return Want::Nothing;
            }
            KeyCode::Char(c) if !ctrl && !alt && app.mode == Mode::Search => {
                return app.grep_type(c);
            }
            _ => {}
        }
    }

    match app.mode {
        Mode::Search => match key.code {
            // In search mode a space is a space: it separates two terms.
            KeyCode::Char(c) if !ctrl => app.insert(c),
            KeyCode::Backspace => app.backspace(),
            KeyCode::Left => {
                app.v2.editing = false;
                app.caret = app.query[..app.caret]
                    .char_indices()
                    .next_back()
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                app.dirty = true;
                Want::Nothing
            }
            KeyCode::Right => {
                app.v2.editing = false;
                if let Some(c) = app.query[app.caret..].chars().next() {
                    app.caret += c.len_utf8();
                    app.dirty = true;
                }
                Want::Nothing
            }
            // `Esc` empties the query before it changes the mode.
            KeyCode::Esc => {
                if app.query.is_empty() {
                    app.mode = Mode::Move;
                    app.dirty = true;
                    Want::Nothing
                } else {
                    app.query.clear();
                    app.caret = 0;
                    app.typed()
                }
            }
            _ => Want::Nothing,
        },
        Mode::Move => match key.code {
            // `m`, because a terminal has no right button. In move mode only:
            // a bare letter belongs to the query while searching.
            KeyCode::Char('m') => {
                app.open_menu();
                Want::Nothing
            }
            KeyCode::Char(' ') => app.pick(),
            KeyCode::Char('j') => app.walk(1),
            KeyCode::Char('k') => app.walk(-1),
            KeyCode::Char('d') => app.walk(page / 2),
            KeyCode::Char('u') => app.walk(-page / 2),
            KeyCode::Char('g') => app.go(0),
            KeyCode::Char('G') => app.go(usize::MAX),
            KeyCode::Char('q') => {
                app.leaving = true;
                Want::Leave
            }
            // Back to typing, the two ways every editor offers.
            KeyCode::Char('i') | KeyCode::Char('/') => {
                app.mode = Mode::Search;
                app.dirty = true;
                Want::Nothing
            }
            KeyCode::Esc => {
                app.mode = Mode::Search;
                app.dirty = true;
                Want::Nothing
            }
            _ => Want::Nothing,
        },
    }
}

/// A page still has to be asked for when the cursor moves; only one of the page
/// and the peek can be returned.
fn follow_peek(app: &mut App, want: Want) -> Want {
    let peek = app.repeek();
    match (&want, &peek) {
        // The page matters more: without it there is nothing to peek at.
        (Want::Page { .. }, _) => want,
        (_, Want::Peek(..)) => peek,
        _ => want,
    }
}

/// Press whatever the open panel's cursor is on.
fn panel_press(app: &mut App) -> Want {
    match app.panel {
        Panel::Rules => match app.toggle_rule() {
            Some(off) => Want::OffRules(off),
            None => Want::Nothing,
        },
        Panel::Disks => app.press_disk(),
        // Nothing to press where nothing can be bound: the panel is a sentence.
        Panel::Key if !app.key_can => Want::Nothing,
        Panel::Key if app.panel_at == 0 => app.bind_key(),
        Panel::Key => app.drop_key(),
        Panel::Faces => app.run_face(app.panel_at),
        Panel::Menu => app.menu_pick(),
        Panel::Openers => app.open_with(),
        Panel::Columns => app.pick_column(),
        // Enter on the line being typed into means yes.
        Panel::Ask if app.panel_at == 0 => app.ask_answer(2),
        Panel::Ask => app.ask_answer(app.panel_at),
        // The key and the faces are panels of their own, reached from here.
        Panel::General => match app.panel_at {
            3 => {
                app.show(Panel::Key);
                Want::Hotkey(Deed::Read)
            }
            4 => {
                app.show(Panel::Faces);
                Want::Nothing
            }
            _ => app.general_side(1),
        },
        Panel::Later => app.later_side(1, true),
        Panel::Searching => app.searching_side(1),
        Panel::Lens => app.lens_press(false),
        Panel::Keys | Panel::About | Panel::None => Want::Nothing,
    }
}

/// Another section of the settings, and what it needs asked for.
fn settings_opened(app: &mut App, by: isize) -> Want {
    let want = app.settings_step(by);
    if app.panel == Panel::General {
        // The key's line says what is bound: asked again each time.
        return Want::Hotkey(Deed::Read);
    }
    want
}

/// Text arriving in one piece — a paste rather than typing. Newlines become
/// spaces, which is what they mean in a query.
pub fn pasted(app: &mut App, text: &str) -> Want {
    let text = text.replace(['\n', '\r', '\t'], " ");
    let mut want = Want::Nothing;
    for c in text.chars() {
        want = app.insert(c);
    }
    app.mode = Mode::Search;
    want
}

/// What is on the clipboard, if anything can say.
fn paste() -> Option<String> {
    for (tool, args) in [
        ("wl-paste", &["--no-newline"][..]),
        ("xclip", &["-selection", "clipboard", "-o"][..]),
        ("xsel", &["--clipboard", "--output"][..]),
    ] {
        if let Ok(out) = std::process::Command::new(tool).args(args).output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// What the mouse does: the wheel moves whatever is under it, a press acts on
/// wherever it landed. Where it landed decides what it means — see [`spot_at`].
pub fn mouse(app: &mut App, m: MouseEvent, size: (u16, u16)) -> Want {
    let spot = spot_at(app, m.column, m.row, size);
    // A terminal draws no hover of its own: what is under the pointer is
    // remembered here, and the drawing lights it.
    if app.hover != spot {
        app.hover = spot;
        app.dirty = true;
    }
    // The pill follows the pointer onto a capsule, stays while it crosses to
    // the pill, and goes when it leaves both — unless the keyboard chose it.
    match spot {
        Spot::GrepCap(piece, alt) => {
            let pill = Some(crate::v2::Pill {
                piece,
                alt,
                by_key: false,
            });
            if app.v2.grep_pill != pill {
                app.v2.grep_pill = pill;
                app.dirty = true;
            }
        }
        Spot::GrepPill(_) => {}
        _ if app.v2.grep_pill.is_some_and(|p| !p.by_key) => {
            app.v2.grep_pill = None;
            app.dirty = true;
        }
        _ => {}
    }
    match m.kind {
        MouseEventKind::Moved => Want::Nothing,
        // A drag has to be followed while the button is down, not on release.
        MouseEventKind::Drag(MouseButton::Left) => match app.pressed {
            Spot::Bar(_) => {
                let (_, height) = size;
                let strip_high: u16 = if height >= 20 && !app.strip.is_empty() {
                    3
                } else {
                    0
                };
                let list_to = height.saturating_sub(1 + strip_high);
                let top = crate::draw::list_top(app);
                let high = list_to.saturating_sub(top + 1);
                let at = m.row.saturating_sub(top).min(high);
                app.drag_bar(at, high)
            }
            // Pulled off its row: a drag out, which the window's tray does.
            // The press is spent, so the release selects nothing.
            Spot::Row(row) if spot != app.pressed => {
                app.pressed = Spot::Nothing;
                let paths = app.drag_rows(row);
                app.drag_out(&paths)
            }
            _ => Want::Nothing,
        },
        MouseEventKind::ScrollDown => match spot {
            Spot::Rail(_) => {
                app.rail_walk(1);
                Want::Nothing
            }
            Spot::Panel(_) => {
                app.panel_walk(1);
                Want::Nothing
            }
            _ => app.walk(3),
        },
        MouseEventKind::ScrollUp => match spot {
            Spot::Rail(_) => {
                app.rail_walk(-1);
                Want::Nothing
            }
            Spot::Panel(_) => {
                app.panel_walk(-1);
                Want::Nothing
            }
            _ => app.walk(-3),
        },
        // Pressed, then done on the release: sliding off cancels it.
        MouseEventKind::Down(MouseButton::Left) => {
            app.pressed = spot;
            app.dirty = true;
            Want::Nothing
        }
        MouseEventKind::Up(MouseButton::Left) => {
            let pressed = std::mem::take(&mut app.pressed);
            app.dirty = true;
            if pressed != spot || pressed == Spot::Nothing {
                // Let go somewhere else: nothing happens, as everywhere else.
                // The settings are a screen, not a panel: a stray press leaves
                // them as they are.
                if !app.settings && app.panel != Panel::None && !matches!(spot, Spot::Panel(_)) {
                    app.show(app.panel);
                }
                return Want::Nothing;
            }
            match spot {
                // Plain: this row alone. `Ctrl`: this as well. `Shift`: the run.
                Spot::Row(row) => {
                    app.in_rail = false;
                    // The second click on one row within the double-click time:
                    // the location shows the row in its folder, anywhere else
                    // opens it, as Enter does.
                    let now = std::time::Instant::now();
                    let double = m.modifiers.is_empty()
                        && app.clicked.is_some_and(|(r, at)| {
                            r == row && now.duration_since(at) < DOUBLE_CLICK
                        });
                    app.clicked = (!double).then_some((row, now));
                    if double {
                        let (width, _) = size;
                        let from = if app.rail_drawn(width) {
                            crate::draw::RAIL_WIDE
                        } else {
                            0
                        };
                        let on_location = crate::draw::column_at(
                            m.column.saturating_sub(from),
                            width - from,
                            &app.columns,
                        )
                        .is_some_and(|c| app.columns[c].id == "path");
                        app.go(row);
                        return open(app, on_location);
                    }
                    if m.modifiers.contains(KeyModifiers::SHIFT) {
                        app.pick_to(row)
                    } else if m.modifiers.contains(KeyModifiers::CONTROL) {
                        let want = app.go(row);
                        app.pick();
                        want
                    } else {
                        app.pick_only(row)
                    }
                }
                // Marked by a press, started by a second one in time.
                Spot::App(i) => {
                    app.in_rail = false;
                    let now = std::time::Instant::now();
                    let double = app.apps.clicked.is_some_and(|(at, then)| {
                        at == i && now.duration_since(then) < DOUBLE_CLICK
                    });
                    app.apps.clicked = (!double).then_some((i, now));
                    app.apps.sel = Some(i);
                    if double {
                        return app.apps_start(m.modifiers.contains(KeyModifiers::SHIFT));
                    }
                    Want::Nothing
                }
                // The mark is a checkbox: it adds and removes, never replaces.
                Spot::Tick(row) => {
                    app.in_rail = false;
                    let want = app.go(row);
                    app.pick();
                    want
                }
                Spot::Rail(at) => {
                    app.in_rail = true;
                    app.rail_at = at;
                    app.rail_press()
                }
                Spot::Strip(at) => {
                    let days = app.strip[at].0;
                    app.press_filter(&scour_ui::query::of_age(days))
                }
                Spot::Panel(at) => {
                    let area = ratatui::layout::Rect::new(0, 0, size.0, size.1);
                    let cell = crate::draw::panel_cell_at(app, area, m.column, m.row);
                    let shift = m.modifiers.contains(KeyModifiers::SHIFT);
                    if app.panel == Panel::Lens
                        && let Some((_, ch)) = cell
                        && let Some(want) = app.filter_click(at, ch, shift)
                    {
                        return want;
                    }
                    app.panel_at = at;
                    panel_press(app)
                }
                Spot::Section(i) => {
                    let want = app.open_settings(crate::app::SECTIONS[i].0);
                    if app.panel == Panel::General {
                        Want::Hotkey(Deed::Read)
                    } else {
                        want
                    }
                }
                Spot::Head(column) => app.sort_by(column),
                // A press on the track jumps there, the same as a drag to it.
                Spot::Bar(at) => {
                    let (_, height) = size;
                    let strip_high: u16 = if height >= 20 && !app.strip.is_empty() {
                        3
                    } else {
                        0
                    };
                    let list_to = height.saturating_sub(1 + strip_high);
                    app.drag_bar(at, list_to.saturating_sub(crate::draw::list_top(app) + 1))
                }
                Spot::Chip => app.unfilter(),
                Spot::GrepCap(piece, _) => {
                    app.grep_into(piece);
                    Want::Nothing
                }
                Spot::GrepPill(at) => {
                    let laid = crate::draw::grep_laid(app);
                    let deed = app.v2.grep_pill.zip(laid).and_then(|(pill, laid)| {
                        let origin = crate::draw::grep_origin(app, size.0);
                        crate::draw::pill_cells(&app.v2.grep_pattern, &laid, &pill, origin)
                            .get(at)
                            .map(|c| c.0)
                    });
                    match deed {
                        Some(deed) => app.grep_deed(deed),
                        None => Want::Nothing,
                    }
                }
                Spot::GrepMenu(at) => app.grep_menu_choose(Some(at)),
                Spot::Tool(which) => app.tool(which),
                Spot::Reach(own) if own != app.own_only => app.reach_to(own),
                Spot::Reach(_) => Want::Nothing,
                Spot::Deed(which) => app.deed(which),
                Spot::Compare => app.compare(),
                Spot::Query => {
                    app.mode = Mode::Search;
                    Want::Nothing
                }
                Spot::Nothing => Want::Nothing,
            }
        }
        _ => Want::Nothing,
    }
}

/// What is drawn at this column and row. The only place the screen's geometry
/// is read back, because nothing warns when it stops agreeing with `draw`.
pub fn spot_at(app: &App, col: u16, row: u16, size: (u16, u16)) -> Spot {
    use crate::draw::{LIST_TOP, QUERY_HIGH, RAIL_TOP, RAIL_WIDE};
    let (width, height) = size;

    if app.settings {
        let area = ratatui::layout::Rect::new(0, 0, width, height);
        return match crate::draw::settings_hit(app, area, col, row) {
            Some(crate::draw::SettingsHit::Section(i)) => Spot::Section(i),
            Some(crate::draw::SettingsHit::Line(i)) => Spot::Panel(i),
            None => Spot::Nothing,
        };
    }
    if app.panel == Panel::Menu {
        let area = ratatui::layout::Rect::new(0, 0, width, height);
        return match crate::draw::menu_item_at(app, area, col, row) {
            Some(at) => Spot::Panel(at),
            None => Spot::Nothing,
        };
    }
    if app.panel != Panel::None {
        let area = ratatui::layout::Rect::new(0, 0, width, height);
        return match crate::draw::panel_line_at(app, area, col, row) {
            Some(at) => Spot::Panel(at),
            None => Spot::Nothing,
        };
    }

    // The peek's one button, where the drawing last put it.
    if let Some((at, from, to)) = app.compare_at.get()
        && row == at
        && col >= from
        && col < to
    {
        return Spot::Compare;
    }
    // The content field's `:` menu, over the counter line and the list.
    let area = ratatui::layout::Rect::new(0, 0, width, height);
    if let Some(at) = crate::draw::content_menu_at(app, area, col, row) {
        return Spot::GrepMenu(at);
    }
    // The bar of things to do with a selection, along the bottom row.
    if row + 1 == height && !app.picked.is_empty() {
        return match crate::draw::deed_at(app, col, width) {
            Some(which) => Spot::Deed(which),
            None => Spot::Nothing,
        };
    }
    // The counter line: whose files at its start, the tools at its right end.
    if row == QUERY_HIGH
        && let Some(own) = crate::draw::reach_at(app, col)
    {
        return Spot::Reach(own);
    }
    if row == QUERY_HIGH && width >= 90 {
        return match crate::draw::tool_at(app, col, width) {
            Some(which) => Spot::Tool(which),
            None => Spot::Nothing,
        };
    }
    if row < QUERY_HIGH {
        if let Some(spot) = grep_spot(app, col, row, width) {
            return spot;
        }
        if row == crate::draw::QUERY_ROW
            && let Some((from, to)) = crate::draw::chip_at(app)
            && col >= from
            && col < to
        {
            return Spot::Chip;
        }
        return Spot::Query;
    }

    let strip_high: u16 = if height >= 20 && !app.strip.is_empty() {
        3
    } else {
        0
    };
    let list_to = height.saturating_sub(1 + strip_high);
    if strip_high > 0 && row >= list_to && row < list_to + 2 {
        let bands = app.strip.len().max(1);
        let room = width.saturating_sub(2).max(1) as usize;
        let at = (col.saturating_sub(1) as usize * bands / room).min(bands - 1);
        return Spot::Strip(at);
    }

    let railed = app.rail_drawn(width);
    if railed && col < RAIL_WIDE {
        if row < RAIL_TOP || row >= list_to {
            return Spot::Nothing;
        }
        return match app.rail_hit((row - RAIL_TOP) as usize) {
            Some(at) => Spot::Rail(at),
            None => Spot::Nothing,
        };
    }
    // The applications, where the heading was; the heading and the list
    // below them.
    let apps_high = crate::draw::list_top(app) - LIST_TOP;
    if row >= LIST_TOP - 1 && row < LIST_TOP - 1 + apps_high {
        return Spot::App((row + 1 - LIST_TOP) as usize);
    }
    let list_top = LIST_TOP + apps_high;
    // The heading row, one above the list, measured as `draw` measured it.
    if row == list_top - 1 {
        let from = if railed { RAIL_WIDE } else { 0 };
        return match crate::draw::column_at(col.saturating_sub(from), width - from, &app.columns) {
            Some(column) => Spot::Head(column),
            None => Spot::Nothing,
        };
    }
    if row < list_top || row >= list_to {
        return Spot::Nothing;
    }
    // The scrollbar has the last column of the list to itself.
    if col + 1 >= width && app.pages.total() > app.room {
        return Spot::Bar(row - list_top);
    }
    let at = app.top + (row - list_top) as usize;
    if at >= app.pages.total() {
        return Spot::Nothing;
    }
    // The row's first two columns are the age stripe and the tick: pressing
    // there picks the row, pressing the name puts the cursor on it.
    let from = if railed { RAIL_WIDE } else { 0 };
    if col <= from + 1 {
        return Spot::Tick(at);
    }
    Spot::Row(at)
}

/// A capsule of the content field, or a button of the pill above one.
fn grep_spot(app: &App, col: u16, row: u16, width: u16) -> Option<Spot> {
    let laid = crate::draw::grep_laid(app)?;
    let origin = crate::draw::grep_origin(app, width);
    if row == crate::draw::QUERY_ROW {
        let at = (col as usize).checked_sub(origin)?;
        let cap = laid.caps.iter().find(|c| c.from <= at && at < c.to)?;
        let alt = cap
            .alts
            .iter()
            .position(|&(a, b)| a <= at && at < b)
            .unwrap_or(0);
        return Some(Spot::GrepCap(cap.piece, alt));
    }
    if row + 1 == crate::draw::QUERY_ROW {
        let pill = app.v2.grep_pill?;
        let cells = crate::draw::pill_cells(&app.v2.grep_pattern, &laid, &pill, origin);
        let at = col as usize;
        return cells
            .iter()
            .position(|&(_, a, b)| a <= at && at < b)
            .map(Spot::GrepPill);
    }
    None
}

/// How long two clicks on one row may be apart and still be one double-click.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

/// Hand the row under the cursor to the desktop — or show it selected in its
/// folder. Detached: a file manager that takes seconds to start must not hold
/// the keyboard. **A program is shown, never started**: a search lists whatever
/// is in Downloads and in unpacked archives, as the window and the page say.
fn open(app: &mut App, folder: bool) -> Want {
    let Some(hit) = app.here() else {
        return Want::Nothing;
    };
    let is_member = scour_core::path::split_archive_member(&hit.path);
    let disk = is_member.map_or(hit.path.as_str(), |(arch, _)| arch);
    let disk_native = scour_core::path::to_path(disk);
    let runs = !hit.is_dir && scour_core::runs_when_opened(hit.name(), hit.meta.mode);
    let name = hit.name().to_owned();
    if folder || runs {
        scour_openers::reveal(&[disk_native.as_path()]);
        if runs && !folder {
            app.note = app
                .say("{name} is a program: shown in its folder, not run")
                .replace("{name}", &name);
            app.dirty = true;
        }
        return Want::Nothing;
    }
    if is_member.is_some() {
        scour_openers::reveal(&[disk_native.as_path()]);
        return Want::Nothing;
    }
    let _ = scour_openers::open(disk_native.as_os_str());
    Want::Nothing
}

#[cfg(test)]
mod tests;
