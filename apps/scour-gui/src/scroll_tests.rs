//! The list's arithmetic, on a window nobody sees: eight million rows down, where
//! a position from the top is only good to 16 pixels.

use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker};

use super::{MainWindow, Row};
use crate::selection::{row_geometry, scroll_to_keep_row};

struct Hidden(Rc<MinimalSoftwareWindow>);

impl Platform for Hidden {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

/// So many rows, none of them made until it is asked for.
struct Many(std::cell::Cell<usize>, ModelNotify);

impl Model for Many {
    type Data = Row;
    fn row_count(&self) -> usize {
        self.0.get()
    }
    fn row_data(&self, _: usize) -> Option<Row> {
        Some(Row::default())
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.1
    }
}

const ROWS: usize = 8_600_000;

fn window() -> (MainWindow, Rc<Many>) {
    let hidden = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Hidden(hidden))).expect("a platform of its own");
    let w = MainWindow::new().expect("window");
    w.window().set_size(slint::PhysicalSize::new(1200, 800));
    let rows = Rc::new(Many(ROWS.into(), ModelNotify::default()));
    w.set_rows(ModelRc::from(rows.clone()));
    w.show().expect("shown");
    settle();
    (w, rows)
}

/// What the event loop does between two moves: `changed` handlers run.
fn settle() {
    slint::platform::update_timers_and_animations();
}

fn at(w: &MainWindow) -> (i32, f32) {
    (w.get_view_line(), w.get_view_part())
}

fn show(w: &MainWindow, row: usize) {
    let (top, _, _) = row_geometry(w, row, false);
    w.invoke_scroll_by(top);
    settle();
    let (top, _, _) = row_geometry(w, row, false);
    w.invoke_scroll_by(top);
    settle();
}

#[test]
fn small_moves_are_kept_however_far_down() {
    let (w, rows) = window();
    let h = w.global::<super::Theme>().get_row_height();
    for row in [0usize, 49_990, 74_990, 4_400_000, 8_500_000] {
        show(&w, row);
        assert_eq!(at(&w), (row as i32, 0.0));
        // A hundred moves of three pixels are three hundred pixels, both ways.
        for (by, end) in [(3.0, 300.0), (-3.0, 0.0)] {
            for _ in 0..100 {
                w.invoke_scroll_by(by);
                settle();
            }
            let (line, part) = at(&w);
            let moved = (line - row as i32) as f32 * h + part;
            assert!((moved - end).abs() < 0.01, "row {row}: {moved} for {end}");
        }
    }

    // Rows arriving above what is read, and at the end while the end is shown.
    show(&w, 4_400_000);
    w.invoke_scroll_by(7.0);
    w.invoke_shift_rows(3);
    settle();
    assert_eq!(at(&w), (4_400_003, 7.0));
    let last = ROWS - 1;
    show(&w, last - 500);
    let by = scroll_to_keep_row(&w, last, false).expect("below the view");
    w.invoke_scroll_by(by);
    settle();
    assert_eq!(scroll_to_keep_row(&w, last, false), None);
    let before = at(&w);
    rows.0.set(ROWS + 1);
    rows.1.row_added(ROWS, 1);
    settle();
    assert_eq!(at(&w), before, "a new last row moves nothing");

    // A new, short result starts from its top.
    w.invoke_scroll_to(0.0);
    settle();
    assert_eq!(at(&w), (0, 0.0));
}

/// A long way in one direction crosses from one held part into the next without a
/// row skipped or shown twice.
#[test]
fn a_long_scroll_crosses_what_is_held() {
    let (w, _rows) = window();
    let h = w.global::<super::Theme>().get_row_height();
    for step in 1..=400 {
        w.invoke_scroll_by(h * 700.0);
        settle();
        assert_eq!(at(&w), (step * 700, 0.0));
    }
    for step in (0..400).rev() {
        w.invoke_scroll_by(h * -700.0);
        settle();
        assert_eq!(at(&w), (step * 700, 0.0));
    }
}
