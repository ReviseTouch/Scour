//! The applications above the files, for the page: the system's list read in
//! the background and kept, laid out by `scour_ui::apps` exactly as the
//! window lays them out, and started from this process — the person's own.
//!
//! `GET  /api/apps?q=…&lang=…`         the lines a query names; under `app:`
//!                                    the program files the index holds too
//! `GET  /api/apps?icon=<id>&s=<px>`  one line's picture
//! `POST /api/apps?start=<id>`        started; `&folder=1` shows where it is,
//!                                    `&run=yes` answers the question about
//!                                    a program file

use std::net::TcpStream;
use std::sync::{Arc, Mutex};

use scour_apps::{App, Freshness, From, Runs};
use scour_client::Pool;
use scour_core::Catalog;
use scour_proto::{Request, Response};
use scour_ui::apps::{ABOVE, Ask, Named, ONLY, ask_with, order};

use crate::http;

struct Shelf {
    apps: Option<Arc<Vec<App>>>,
    /// `None` while a reading is under way.
    read: Option<Freshness>,
}

static SHELF: Mutex<Shelf> = Mutex::new(Shelf {
    apps: None,
    read: None,
});

/// The list read once now, so the first query finds it; again when stale.
pub(super) fn warm() {
    std::thread::spawn(|| {
        let fresh = Freshness::now();
        let apps = scour_apps::installed();
        if let Ok(mut shelf) = SHELF.lock() {
            shelf.apps = Some(Arc::new(apps));
            shelf.read = Some(fresh);
        }
    });
}

fn installed() -> Arc<Vec<App>> {
    let Ok(mut shelf) = SHELF.lock() else {
        return Arc::default();
    };
    if shelf.read.as_ref().is_some_and(Freshness::stale) {
        shelf.read = None;
        warm();
    }
    shelf.apps.clone().unwrap_or_default()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Program files beside the system's own: the ones started before, and
/// under `app:` the ones the index holds for the query.
fn portables(installed: &[App], runs: &Runs, found: Vec<std::path::PathBuf>) -> Vec<App> {
    let ran = runs
        .iter()
        .map(|(id, _)| std::path::PathBuf::from(id))
        .filter(|p| p.is_absolute());
    scour_apps::program_files(installed, ran.chain(found))
}

/// An id the page sent, found again: one the system lists, a program file
/// started before, or one the index holds — what `app:` lists. Nothing else
/// is started from here; a program file not yet run is asked about first.
fn find(client: &Pool, id: &str) -> Option<App> {
    if let Some(app) = installed().iter().find(|a| a.id == id) {
        return Some(app.clone());
    }
    let runs = Runs::open(&scour_config::runs_path());
    if runs.get(id).is_none()
        && !matches!(
            client.call(Request::Stat {
                path: id.to_owned()
            }),
            Ok(Response::Stat(_))
        )
    {
        return None;
    }
    scour_apps::portable(std::path::Path::new(id))
}

pub(super) fn api_apps(
    stream: &mut TcpStream,
    client: &Pool,
    req: &http::Req,
    launch: bool,
    may_run: bool,
) {
    if let Some(id) = req.param("start") {
        start(stream, client, req, id, launch, may_run);
    } else if let Some(id) = req.param("icon") {
        icon(stream, req, id);
    } else {
        lines(stream, client, req);
    }
}

fn lines(stream: &mut TcpStream, client: &Pool, req: &http::Req) {
    let query = req.param("q").unwrap_or_default();
    // The person's setting, as the page sends it: `above=0` is off.
    let above = req.param("above") != Some("0");
    let (words, limit, only) = match ask_with(query, above) {
        Ask::No => {
            http::json(stream, &serde_json::json!({ "apps": [], "only": false }));
            return;
        }
        Ask::Above(words) => (words, ABOVE, false),
        Ask::Only(words) => (words, ONLY, true),
    };
    let cat = scour_i18n::Catalogue::for_language(req.param("lang").unwrap_or("en"));
    let installed = installed();
    let runs = Runs::open(&scour_config::runs_path());
    let found = if only {
        client
            .call(scour_client::programs(query.to_owned()))
            .map(scour_client::program_paths)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let files = portables(&installed, &runs, found);
    let pool: Vec<&App> = installed.iter().chain(files.iter()).collect();
    let named: Vec<Named> = pool
        .iter()
        .map(|a| {
            let r = runs.get(&a.id).unwrap_or_default();
            Named {
                name: &a.name,
                also: &a.also,
                count: r.count,
                last: r.last,
            }
        })
        .collect();
    let apps: Vec<serde_json::Value> = order(&words, &named, now(), limit)
        .into_iter()
        .map(|i| {
            let a = pool[i];
            serde_json::json!({
                "id": a.id,
                "name": a.name,
                "about": scour_ui::apps::about(
                    &a.generic,
                    &cat.get(a.from.msgid()),
                    a.from == From::Installed,
                    None,
                ),
                // Where it lives: its own column, as in the window.
                "place": a.place().to_string_lossy(),
                "icon": !a.icon.is_empty(),
            })
        })
        .collect();
    http::json(stream, &serde_json::json!({ "apps": apps, "only": only }));
}

fn icon(stream: &mut TcpStream, req: &http::Req, id: &str) {
    let px = req
        .param("s")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(32);
    let Some(app) = installed().iter().find(|a| a.id == id).cloned() else {
        http::fail(stream, "404 Not Found", "no icon");
        return;
    };
    // An entry may name a file rather than a theme's icon.
    if app.icon.starts_with('/') {
        let lower = app.icon.to_ascii_lowercase();
        let kind = if lower.ends_with(".png") {
            "image/png"
        } else if lower.ends_with(".svg") {
            "image/svg+xml"
        } else {
            http::fail(stream, "404 Not Found", "no icon");
            return;
        };
        match std::fs::read(&app.icon) {
            Ok(bytes) => http::cached(stream, kind, &bytes),
            Err(_) => http::fail(stream, "404 Not Found", "no icon"),
        }
        return;
    }
    match scour_show::thumbs::sysicon::web_icon(&format!("app:{}", app.icon), px) {
        Some(ic) => http::cached(stream, ic.content_type, &ic.bytes),
        None => http::fail(stream, "404 Not Found", "no icon"),
    }
}

fn start(
    stream: &mut TcpStream,
    client: &Pool,
    req: &http::Req,
    id: &str,
    launch: bool,
    may_run: bool,
) {
    if !launch {
        http::fail(stream, "403 Forbidden", "opening is off (--no-launch)");
        return;
    }
    let Some(app) = find(client, id) else {
        http::fail(stream, "404 Not Found", "no such application");
        return;
    };
    if req.param("folder") == Some("1") {
        scour_openers::reveal(&[app.path.as_path()]);
        http::json(
            stream,
            &serde_json::json!({ "opened": app.path.parent().unwrap_or(&app.path).to_string_lossy() }),
        );
        return;
    }
    let runs = Runs::open(&scour_config::runs_path());
    if app.from == From::Portable {
        // A program file is the run switch's, as it is in `/api/open`.
        if !may_run {
            scour_openers::reveal(&[app.path.as_path()]);
            http::json(
                stream,
                &serde_json::json!({
                    "opened": app.path.parent().unwrap_or(&app.path).to_string_lossy(),
                    "folder_instead": true,
                }),
            );
            return;
        }
        // Changed since it last ran: asked about again.
        if !runs.trusted(&app.path) && req.param("run") != Some("yes") {
            http::json(stream, &serde_json::json!({ "ask_run": app.name }));
            return;
        }
    }
    started(stream, &app, runs);
}

/// Start it and count the start; what the page says about it.
pub(super) fn started(stream: &mut TcpStream, app: &App, mut runs: Runs) {
    match scour_apps::start(app) {
        Ok(()) => {
            let file = (app.from == From::Portable)
                .then(|| scour_apps::stamp(&app.path))
                .flatten();
            if let Err(e) = runs.record(&app.id, file, now()) {
                eprintln!("scour-web: the start was not counted: {e}");
            }
            http::json(
                stream,
                &serde_json::json!({ "opened": app.path.to_string_lossy(), "ran": app.name }),
            );
        }
        Err(e) => http::fail(stream, "500 Internal Server Error", &e.to_string()),
    }
}
