//! The page's moved keys, ruled by the same `scour_ui::shortcuts` the window
//! uses: what a key is, which line it belongs to and whether it may move are
//! decided here, and the page only names the press and asks.

use super::*;
use scour_ui::faces::Face;
use scour_ui::shortcuts::{self, Custom};
use serde_json::{Value, json};

/// `GET` reads them. `POST` with `bind` (a line's id) and `chord` gives that
/// line the key; with `reset` puts one line back, or every line when empty.
/// Either way the answer is the screen and the map as they now stand, and
/// `told` says what became of the key: taken from another line, or refused.
pub(super) fn api_keys(stream: &mut TcpStream, client: &Pool, req: &http::Req) {
    let mut custom: Custom = match call(client, Request::Settings {}) {
        Ok(Response::Settings(s)) => s.keys.get("page").cloned().unwrap_or_default(),
        Ok(_) => Custom::new(),
        Err(e) => {
            http::fail(stream, "502 Bad Gateway", &e);
            return;
        }
    };
    let mut told = Value::Null;
    let mut moved = false;
    if let (Some(id), Some(chord)) = (req.param("bind"), req.param("chord")) {
        match shortcuts::bind(Face::Page, &mut custom, id, chord) {
            Err(why) => told = json!({ "chord": chord, "why": why }),
            Ok(took) => {
                moved = true;
                if let Some(other) = took {
                    told = json!({ "chord": chord, "took": other.msgid });
                }
            }
        }
    } else if let Some(id) = req.param("reset") {
        moved = true;
        if id.is_empty() {
            custom.clear();
        } else {
            shortcuts::reset(&mut custom, id);
        }
    }
    if moved {
        // The page's map, whole: the window's is another face's and stays.
        let change = match serde_json::from_value(json!({ "keys": { "page": custom } })) {
            Ok(change) => change,
            Err(e) => {
                http::fail(stream, "500 Internal Server Error", &e.to_string());
                return;
            }
        };
        if let Err(e) = call(client, Request::SetSettings { change }) {
            http::fail(stream, "502 Bad Gateway", &e);
            return;
        }
    }
    http::json(stream, &state(&custom, told));
}

/// The screen of keys and the map a press is looked up in, as they stand.
/// `msgid`s, which the page looks up; keys as they are.
pub(super) fn state(custom: &Custom, told: Value) -> Value {
    let lines = shortcuts::lines(Face::Page, custom);
    let map: serde_json::Map<String, Value> = lines
        .iter()
        .filter(|l| !l.fixed)
        .flat_map(|l| {
            shortcuts::alternatives(&l.keys)
                .map(|k| (k.to_string(), Value::String(l.id.to_string())))
                .collect::<Vec<_>>()
        })
        .collect();
    json!({
        "lines": lines
            .iter()
            .map(|l| json!({
                "heading": l.heading,
                "id": l.id,
                "keys": l.keys,
                "msgid": l.msgid,
                "fixed": l.fixed,
                "changed": l.changed,
            }))
            .collect::<Vec<_>>(),
        "map": map,
        "told": told,
    })
}
