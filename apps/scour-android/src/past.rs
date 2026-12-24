//! The searches remembered: the service's list, the one every face keeps
//! (`scour_settings::Settings::history`), newest first. A query is
//! remembered when a file it found is opened or Enter is pressed, never as
//! it is typed; the empty field, focused, offers the last few again.

use crate::{PastLine, Phone, field, found, model, past_pieces, with};
use scour_proto::{Request, Response};
use slint::ComponentHandle;

/// How many automatic popup offers vs how many the history button opens.
const SHOWN_AUTO: usize = 3;
const SHOWN_BUTTON: usize = 6;

/// How long the first ask waits for a service that is still starting.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// The list as the service keeps it, asked on a thread; at the start the
/// service may not be listening yet, and it is asked again until it is.
pub(crate) fn load(w: &Phone) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let list = loop {
            match found::pool().call(Request::Settings {}) {
                Ok(Response::Settings(s)) => break Some(s.history),
                _ if start.elapsed() < PATIENCE => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                _ => break None,
            }
        };
        let _ = weak.upgrade_in_event_loop(move |w| {
            if let Some(list) = list {
                with(|s| s.past = list);
                draw(&w);
            }
        });
    });
}

/// The rows the empty field or history button offers; none while off.
pub(crate) fn draw(w: &Phone) {
    let Some(rows) = with(|s| {
        if !s.settings.remember {
            return Vec::new();
        }
        let limit = if s.settings.past_auto {
            SHOWN_AUTO
        } else {
            SHOWN_BUTTON
        };
        s.past
            .iter()
            .take(limit)
            .map(|q| PastLine {
                pieces: model(past_pieces(q, &s.words, &s.volumes)),
            })
            .collect()
    }) else {
        return;
    };
    if rows.is_empty() {
        w.set_past_open(false);
    }
    w.set_past(model(rows));
}

/// The query remembered, as the desktop's `remember` does it: trimmed, as
/// it is sent, and not again when it is already the newest.
pub(crate) fn remember(w: &Phone) {
    let Some(Some(q)) = with(|s| {
        if !s.settings.remember {
            return None;
        }
        let q = field::remembered(&field::sendable(&s.query));
        if q.is_empty() || s.past.first() == Some(&q) {
            return None;
        }
        s.past.retain(|p| *p != q);
        s.past.insert(0, q.clone());
        s.past.truncate(scour_settings::HISTORY);
        Some(q)
    }) else {
        return;
    };
    draw(w);
    std::thread::spawn(move || {
        let _ = found::pool().call(Request::SetSettings {
            change: scour_settings::Change {
                remember: Some(q),
                ..Default::default()
            },
        });
    });
}

/// One search forgotten, by its row; or every one.
pub(crate) fn forget(w: &Phone, at: Option<usize>) {
    let Some(list) = with(|s| {
        match at {
            Some(i) if i < s.past.len() => {
                s.past.remove(i);
            }
            Some(_) => return None,
            None => s.past.clear(),
        }
        Some(s.past.clone())
    })
    .flatten() else {
        return;
    };
    draw(w);
    std::thread::spawn(move || {
        let _ = found::pool().call(Request::SetSettings {
            change: scour_settings::Change {
                history: Some(list),
                ..Default::default()
            },
        });
    });
}
