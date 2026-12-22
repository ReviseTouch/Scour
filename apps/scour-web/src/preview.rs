//! A file's bytes for the preview panel: text, a range of it, or the whole.

use super::*;
use scour_client::Pool;
use scour_proto::{Request, Response};
use scour_show::page::{Bytes, Sent};
use std::io::Write;
use std::net::TcpStream;

/// The contents of one file, if it is something a browser can draw. Fenced as
/// `/api/open` is, so `..` needs no handling: a traversal that escapes the
/// roots lands somewhere the index has never heard of.
pub(super) fn api_preview(
    stream: &mut TcpStream,
    client: &Pool,
    req: &http::Req,
    pictures_allowed: bool,
) {
    let Some(path) = req.param("path").filter(|p| !p.is_empty()) else {
        http::fail(stream, "400 Bad Request", "no path");
        return;
    };
    let entry = match call(
        client,
        Request::Stat {
            path: path.to_owned(),
        },
    ) {
        Ok(Response::Stat(e)) => e,
        Ok(_) => {
            http::fail(stream, "502 Bad Gateway", "unexpected reply");
            return;
        }
        // Not in the index, or under no configured root: not ours to read.
        Err(e) => {
            http::fail(stream, "404 Not Found", &e);
            return;
        }
    };

    // A packed file's every entry, for the preview's folder view: the rows of
    // the service's listing, as `scour_ui::archive` takes them.
    if req.param("archive") == Some("1") {
        match call(
            client,
            Request::Flow {
                path: entry.path.clone(),
                archive: true,
            },
        ) {
            Ok(Response::Flow(flow)) => http::json(stream, &entries_json(&flow)),
            Ok(_) => http::fail(stream, "502 Bad Gateway", "unexpected reply"),
            Err(e) => http::fail(stream, "415 Unsupported Media Type", &e),
        }
        return;
    }

    // A word processor's document, drawn by this program as a page of its own.
    if req.param("flow") == Some("1") {
        match call(
            client,
            Request::Flow {
                path: entry.path.clone(),
                archive: false,
            },
        ) {
            Ok(Response::Flow(mut flow)) => {
                let cat = scour_i18n::Catalogue::for_language(req.param("lang").unwrap_or("en"));
                flow.say(&|msgid| cat.get(msgid).into_owned());
                let locale = scour_show::flow::Locale::of(req.param("lang").unwrap_or("en"));
                // The search's finds in this file, a line each: marked in it.
                let words: Vec<&str> = req
                    .param("m")
                    .map_or_else(Vec::new, |m| m.lines().collect());
                let marks = scour_show::flow::Marks::new(&words);
                if let Err(e) = send_flow(stream, &flow, &locale, &marks) {
                    http::fail(stream, "500 Internal Server Error", &e.to_string());
                }
            }
            Ok(_) => http::fail(stream, "502 Bad Gateway", "unexpected reply"),
            Err(e) => http::fail(stream, "415 Unsupported Media Type", &e),
        }
        return;
    }

    let mut _scoped = None;
    let native = match scour_core::path::split_archive_member(&entry.path) {
        Some((arch, inner)) if !entry.is_dir => {
            let max_bytes = match call(client, Request::Settings {}) {
                Ok(Response::Settings(s)) => s.zip_preview_max_bytes(),
                _ => scour_show::member::DEFAULT_PREVIEW_MAX,
            };
            let lang = req.param("lang").unwrap_or("tr");
            if entry.meta.size.max(0) as u64 > max_bytes {
                if req.param("meta") == Some("1") {
                    http::json(
                        stream,
                        &serde_json::json!({
                            "shape": "too_large",
                            "type": "",
                            "size": entry.meta.size,
                            "limit": max_bytes,
                            "opens": true,
                            "filetype": scour_show::filetype::identify(&entry.path, None, lang),
                        }),
                    );
                } else {
                    http::fail(
                        stream,
                        "413 Content Too Large",
                        "entry exceeds ZIP preview size limit",
                    );
                }
                return;
            }
            let arch_os = scour_core::path::to_path(arch);
            match scour_show::member::scoped_member(&arch_os, inner, max_bytes, None) {
                Ok(guard) => {
                    let p = guard.path().to_path_buf();
                    _scoped = Some(guard);
                    p
                }
                Err(scour_show::member::MemberError::TooLarge { size, limit }) => {
                    if req.param("meta") == Some("1") {
                        http::json(
                            stream,
                            &serde_json::json!({
                                "shape": "too_large",
                                "type": "",
                                "size": size,
                                "limit": limit,
                                "opens": true,
                                "filetype": scour_show::filetype::identify(&entry.path, None, lang),
                            }),
                        );
                    } else {
                        http::fail(
                            stream,
                            "413 Content Too Large",
                            "entry exceeds ZIP preview size limit",
                        );
                    }
                    return;
                }
                Err(_) => {
                    http::fail(stream, "415 Unsupported Media Type", "cannot unpack entry");
                    return;
                }
            }
        }
        _ => scour_core::path::to_path(&entry.path),
    };
    let p = native.as_path();
    let kind = entry.kind().token();
    let sent = Sent::of(icons::file(&entry.path, p), entry.is_dir);
    let width = req.param("w").and_then(|v| v.parse::<u32>().ok());
    if sent.is_paged()
        && let Some(n) = req.param("page").and_then(|v| v.parse::<u32>().ok())
    {
        match sent.page(n, width) {
            Some(png) => send_png(stream, &png),
            None => http::fail(stream, "404 Not Found", "no such page"),
        }
        return;
    }
    // The probe: a page must not learn a file is unshowable by fetching four
    // gigabytes of it. It asks, then points an `<img>` at the same URL.
    if req.param("meta") == Some("1") {
        // Asked, not decided here: one answer for all four frontends.
        let look = match call(
            client,
            Request::Preview {
                path: entry.path.clone(),
                at: None,
                line: None,
            },
        ) {
            Ok(Response::Preview(l)) => l,
            Ok(_) => {
                http::fail(stream, "502 Bad Gateway", "unexpected reply");
                return;
            }
            Err(e) => {
                http::fail(stream, "502 Bad Gateway", &e);
                return;
            }
        };
        let shown = sent.shown(&look);
        let lang = req.param("lang").unwrap_or("tr");
        let filetype = (!entry.is_dir)
            .then(|| {
                let head = (!look.magic_head.is_empty()).then_some(look.magic_head.as_slice());
                scour_show::filetype::identify(&entry.path, head, lang)
            })
            .flatten();
        http::json(
            stream,
            &serde_json::json!({
                "shape": shown.shape,
                "type": shown.kind,
                "size": entry.meta.size,
                // The fallback for formats a browser cannot open at all.
                "thumb": sent.has_stand_in(kind),
                // Whether there is a previewer, so the button leads somewhere.
                "native": QUICKLOOK.get().and_then(|q| q.as_ref()).is_some(),
                // A word processor's document that flows: `?flow=1`.
                "flow": look.flow,
                // What can be seen in a file nothing draws, asked for the same
                // way, where there is no picture of it.
                "seen": look.seen && !sent.has_picture(),
                // A packed file whose entries open as folders: `?archive=1`.
                "opens": look.opens,
                // Pages that are pictures: how many, and the first one's
                // height over its width, `?page=N&w=W` each.
                "pages": shown.pages.map(|i| i.pages),
                "aspect": shown.pages.map(|i| i.aspect),
                "filetype": filetype,
            }),
        );
        return;
    }
    if sent.is_drawn() {
        let ask = |side| {
            let _ = call(
                client,
                Request::Thumbnails {
                    files: vec![entry.path.clone()],
                    size: Some(side),
                },
            );
        };
        match sent.picture(width, kind, pictures_allowed.then_some(&ask)) {
            Some(png) => send_png(stream, &png),
            None => http::fail(stream, "415 Unsupported Media Type", "nothing to show"),
        }
        return;
    }

    // The framing is here and the bytes are not: the one route answering with
    // bytes this program did not write.
    let result = match sent.bytes(entry.is_dir) {
        Bytes::Text => send_text(
            stream,
            p,
            req.param("at").and_then(|v| v.parse().ok()),
            req.param("line").and_then(|v| v.parse().ok()),
        ),
        Bytes::Whole(kind) => send_whole(stream, p, kind),
        Bytes::Streamed(from, kind) => send_stream(stream, &from, kind, req.header("range")),
        Bytes::Words => match call(
            client,
            Request::Preview {
                path: entry.path.clone(),
                at: None,
                line: None,
            },
        ) {
            Ok(Response::Preview(look)) if !look.head.is_empty() => send_words(stream, &look),
            _ => {
                http::fail(stream, "415 Unsupported Media Type", "nothing to show");
                return;
            }
        },
        Bytes::Failed => {
            http::fail(
                stream,
                "415 Unsupported Media Type",
                "could not convert document",
            );
            return;
        }
        // 415 rather than 404: the file is there, and cannot be shown.
        Bytes::Nothing => {
            http::fail(stream, "415 Unsupported Media Type", "nothing to show");
            return;
        }
    };
    match result {
        Ok(true) => {}
        // Refused by size: a picture has no useful partial rendering.
        Ok(false) => http::fail(stream, "413 Payload Too Large", "too big to show"),
        // No header has been written yet, so a status line still answers.
        Err(e) => http::fail(stream, "500 Internal Server Error", &e.to_string()),
    }
}

/// The headers every preview carries: `nosniff` so a browser cannot overrule a
/// `text/plain`, and `sandbox` so an SVG opened at its own URL lands in an
/// opaque origin with scripts off.
const PREVIEW_HEADERS: &str = "Cache-Control: no-store\r\n\
     X-Content-Type-Options: nosniff\r\n\
     Content-Security-Policy: sandbox; default-src 'none'\r\n\
     Connection: close\r\n";

/// A page or a picture drawn here.
fn send_png(stream: &mut TcpStream, png: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: image/png\r\n\
         Content-Length: {}\r\n\
         {PREVIEW_HEADERS}\r\n",
        png.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(png))
        .and_then(|()| stream.flush());
}

/// The listing's one sheet as entries — name, size, date, and whether it is
/// a folder, which the listing says in bold — and whether it was cut.
fn entries_json(flow: &scour_show::flow::Flow) -> serde_json::Value {
    let sheet = flow.blocks.iter().find_map(|b| match b {
        scour_show::flow::Block::Sheet(s) => Some(s),
        _ => None,
    });
    let Some(sheet) = sheet else {
        return serde_json::json!({ "entries": [], "cut": false });
    };
    let entries: Vec<serde_json::Value> = sheet
        .rows
        .iter()
        .skip(1)
        .filter_map(|r| {
            let cell = |i: usize| r.cells.get(i).map_or("", |c| c.text.as_str());
            let name = r.cells.first()?;
            Some(serde_json::json!({
                "path": name.text,
                "size": cell(1),
                "when": cell(2),
                "folder": name.bold,
            }))
        })
        .collect();
    serde_json::json!({ "entries": entries, "cut": sheet.cut })
}

/// A document's words as the service read them, framed as a text file's head.
fn send_words(stream: &mut TcpStream, look: &scour_show::Look) -> std::io::Result<bool> {
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         X-Scour-Complete: {}\r\n\
         X-Scour-Size: {}\r\n\
         X-Scour-From: 0\r\n\
         X-Scour-First-Line: 1\r\n\
         {PREVIEW_HEADERS}\r\n",
        look.head.len(),
        u64::from(!look.cut),
        look.len,
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(look.head.as_bytes())?;
    stream.flush()?;
    Ok(true)
}

/// A flow's page. Its own policy, not [`PREVIEW_HEADERS`]': the page has
/// pictures, as `data:` URLs, and styles, inline — and still no script, nothing
/// fetched, and an opaque origin of its own.
fn send_flow(
    stream: &mut TcpStream,
    flow: &scour_show::flow::Flow,
    locale: &scour_show::flow::Locale,
    marks: &scour_show::flow::Marks,
) -> std::io::Result<()> {
    let page = scour_show::flow::html(flow, locale, marks);
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'\r\n\
         Referrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n",
        page.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(page.as_bytes())?;
    stream.flush()
}

/// The head of a text file, or the stretch around `at` (a byte) or `line`
/// (counted from one): where a content search found something.
fn send_text(
    stream: &mut TcpStream,
    p: &std::path::Path,
    at: Option<u64>,
    line: Option<u64>,
) -> std::io::Result<bool> {
    let near = scour_show::text_near(p, at, line)?;
    let (text, len) = (near.text, near.len);
    let whole = !near.cut && near.from == 0;
    // A header, not a note in the body, which would read as part of the file.
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         X-Scour-Complete: {}\r\n\
         X-Scour-Size: {len}\r\n\
         X-Scour-From: {}\r\n\
         X-Scour-First-Line: {}\r\n\
         {PREVIEW_HEADERS}\r\n",
        text.len(),
        u64::from(whole),
        near.from,
        near.first_line,
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(text.as_bytes())?;
    stream.flush()?;
    Ok(true)
}

fn send_whole(stream: &mut TcpStream, p: &std::path::Path, kind: &str) -> std::io::Result<bool> {
    let Some(len) = scour_show::whole_len(p)? else {
        return Ok(false);
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {kind}\r\n\
         Content-Length: {len}\r\n\
         {PREVIEW_HEADERS}\r\n"
    );
    stream.write_all(head.as_bytes())?;
    scour_show::write_span(p, 0, len, stream)?;
    stream.flush()?;
    Ok(true)
}

fn send_stream(
    stream: &mut TcpStream,
    p: &std::path::Path,
    kind: &str,
    range: Option<&str>,
) -> std::io::Result<bool> {
    let len = scour_show::len_of(p)?;
    let asked = range.and_then(|r| scour_show::parse_range(r, len));
    let (status, from, count) = match asked {
        Some((from, to)) => ("206 Partial Content", from, to - from + 1),
        None => ("200 OK", 0, len),
    };
    let mut head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {kind}\r\n\
         Content-Length: {count}\r\n\
         Accept-Ranges: bytes\r\n"
    );
    if asked.is_some() {
        head.push_str(&format!(
            "Content-Range: bytes {from}-{}/{len}\r\n",
            from + count - 1
        ));
    }
    head.push_str(PREVIEW_HEADERS);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    scour_show::write_span(p, from, count, stream)?;
    stream.flush()?;
    Ok(true)
}
