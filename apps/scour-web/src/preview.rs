//! A file's bytes for the preview panel: text, a range of it, or the whole.

use super::*;
use scour_client::Pool;
use scour_proto::{Request, Response};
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
            Ok(Response::Flow(flow)) => {
                let locale = scour_flow::Locale::of(req.param("lang").unwrap_or("en"));
                // The search's finds in this file, a line each: marked in it.
                let words: Vec<&str> = req
                    .param("m")
                    .map_or_else(Vec::new, |m| m.lines().collect());
                let marks = scour_flow::Marks::new(&words);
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
                _ => scour_extract::member::DEFAULT_PREVIEW_MAX,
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
                            "filetype": scour_filetype::identify(&entry.path, None, lang),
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
            match scour_extract::member::scoped_member(&arch_os, inner, max_bytes, None) {
                Ok(guard) => {
                    let p = guard.path().to_path_buf();
                    _scoped = Some(guard);
                    p
                }
                Err(scour_extract::member::MemberError::TooLarge { size, limit }) => {
                    if req.param("meta") == Some("1") {
                        http::json(
                            stream,
                            &serde_json::json!({
                                "shape": "too_large",
                                "type": "",
                                "size": size,
                                "limit": limit,
                                "opens": true,
                                "filetype": scour_filetype::identify(&entry.path, None, lang),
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
    // A file a plugin makes pages of is a PDF here, made by this bridge as
    // the window makes it: the person's own program, as them, never the
    // service (`scour_preview::plugins`). Made now, at the probe, so a
    // plugin that makes none leaves the file shown as it was without one —
    // its words, as the window leaves them.
    let made = (!entry.is_dir)
        .then(|| scour_preview::plugins::made(p))
        .flatten()
        // A PDF under another name — Illustrator's — is sent as the PDF it is.
        .or_else(|| {
            (!entry.is_dir && scour_preview::doc::pdf_by_another_name(p)).then(|| native.clone())
        })
        // An XPS's pages, written as SVG here as the window writes them.
        .or_else(|| {
            (!entry.is_dir)
                .then(|| scour_preview::xps::pages(p))
                .flatten()
        });
    // Pages that are pictures — a plugin's SVG pages, a TIFF of several, a
    // DjVu — are drawn here a page a request, as the window draws them, and
    // sent as PNGs: a browser has neither, and one drawing is shown by both
    // faces.
    let pictures = match &made {
        Some(m) => m.is_dir().then(|| m.clone()),
        None => (!entry.is_dir
            && ((scour_preview::pages::is_tiff(p) && scour_preview::pages::tiff_is_paged(p))
                || (scour_preview::djvu::is_djvu(p) && scour_preview::djvu::can_draw())))
        .then(|| native.clone()),
    };
    if let (Some(source), Some(page)) = (
        &pictures,
        req.param("page").and_then(|v| v.parse::<u32>().ok()),
    ) {
        let width = req
            .param("w")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(900)
            .clamp(64, 2400);
        match scour_preview::doc::render_page(source, page.max(1), width)
            .and_then(|drawn| scour_preview::pages::png(&drawn))
        {
            Some(png) => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: image/png\r\n\
                     Content-Length: {}\r\n\
                     {PREVIEW_HEADERS}\r\n",
                    png.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&png))
                    .and_then(|()| stream.flush());
            }
            None => http::fail(stream, "404 Not Found", "no such page"),
        }
        return;
    }
    // A picture no browser decodes — a camera's raw file, a TGA, HEIC, JXL,
    // PSD, Krita's — drawn here as the window draws it, and sent as a PNG
    // (`scour_preview::picture`). A format a browser already draws (AVIF) is
    // sent whole as it is; an `.hdr`, `.dds` or `.ff` that is text stays text.
    let drawn = made.is_none()
        && !entry.is_dir
        && !scour_preview::picture::sent_whole(p)
        && scour_preview::picture::draws_this(p);
    if drawn && req.param("meta") != Some("1") {
        let side = req
            .param("w")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1600)
            .clamp(64, 4096);
        let allow_thumb =
            side <= 1024 || (req.param("w").is_none() && scour_preview::picture::prefers_system(p));
        let px = side.min(1024);
        let cached = allow_thumb
            .then(|| scour_thumbs::cache::existing_for(&entry.path, px))
            .flatten()
            .and_then(|c| std::fs::read(c).ok())
            .or_else(|| {
                if !pictures_allowed
                    || !allow_thumb
                    || scour_thumbs::native::available()
                    || !scour_preview::picture::prefers_system(p)
                    || scour_thumbs::cache::failure(&entry.path).is_file()
                    || !scour_thumbs::may(&entry.path, entry.kind().token())
                {
                    return None;
                }
                let _ = call(
                    client,
                    Request::Thumbnails {
                        files: vec![entry.path.clone()],
                        size: Some(px),
                    },
                );
                scour_thumbs::cache::existing_for(&entry.path, px)
                    .and_then(|c| std::fs::read(c).ok())
            });
        match cached.or_else(|| {
            scour_preview::picture::draw(p, side).and_then(|d| scour_preview::pages::png(&d))
        }) {
            Some(png) => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: image/png\r\n\
                     Content-Length: {}\r\n\
                     {PREVIEW_HEADERS}\r\n",
                    png.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&png))
                    .and_then(|()| stream.flush());
            }
            None => http::fail(stream, "415 Unsupported Media Type", "nothing to show"),
        }
        return;
    }
    // A plugin's PDF is streamed; its SVG pages are only ever asked a page at
    // a time, above, and the file itself is what it was without them.
    let shape = if made.as_ref().is_some_and(|m| m.is_file()) {
        scour_preview::Shape::Streamed("application/pdf")
    } else {
        scour_preview::shape_of(p, entry.is_dir)
    };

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
        // The service, which never runs a plugin, does not know of its pages;
        // pages that are pictures are counted here, where they are drawn.
        let paged = pictures
            .as_ref()
            .and_then(|_| scour_preview::doc::prepare(p))
            .map(|doc| doc.info);
        let (shape, kind) = if paged.is_some() {
            ("pages".to_owned(), "image/png".to_owned())
        } else if made.is_some() {
            ("pdf".to_owned(), "application/pdf".to_owned())
        } else if drawn {
            ("image".to_owned(), "image/png".to_owned())
        } else {
            (look.shape, look.kind)
        };
        let lang = req.param("lang").unwrap_or("tr");
        let filetype = (!entry.is_dir)
            .then(|| {
                let head = (!look.magic_head.is_empty()).then_some(look.magic_head.as_slice());
                scour_filetype::identify(&entry.path, head, lang)
            })
            .flatten();
        http::json(
            stream,
            &serde_json::json!({
                "shape": shape,
                "type": kind,
                "size": entry.meta.size,
                // The fallback for formats a browser cannot open at all.
                "thumb": icons::has_thumbnail(&entry.path, entry.kind())
                    || (entry.kind() == scour_core::Kind::Video
                        && scour_media::first_frame(p, 64).is_some())
                    || (scour_thumbs::native::available()
                        && !scour_thumbs::never_for(entry.kind().token())),
                // Whether there is a previewer, so the button leads somewhere.
                "native": QUICKLOOK.get().and_then(|q| q.as_ref()).is_some(),
                // A word processor's document that flows: `?flow=1`.
                "flow": look.flow,
                // A packed file whose entries open as folders: `?archive=1`.
                "opens": look.opens,
                // Pages that are pictures: how many, and the first one's
                // height over its width, `?page=N&w=W` each.
                "pages": paged.map(|i| i.pages),
                "aspect": paged.map(|i| i.aspect),
                "filetype": filetype,
            }),
        );
        return;
    }

    // The framing is here and the bytes are not: the one route answering with
    // bytes this program did not write.
    let result = match shape {
        scour_preview::Shape::Text => send_text(
            stream,
            p,
            req.param("at").and_then(|v| v.parse().ok()),
            req.param("line").and_then(|v| v.parse().ok()),
        ),
        scour_preview::Shape::Whole(kind) => send_whole(stream, p, kind),
        scour_preview::Shape::Streamed(kind) => {
            if let Some(pdf) = made.as_ref().filter(|m| m.is_file()) {
                send_stream(stream, pdf, kind, req.header("range"))
            } else if scour_preview::office::is_office(p) {
                let Some(pdf) = scour_preview::office::to_pdf(p) else {
                    http::fail(
                        stream,
                        "415 Unsupported Media Type",
                        "could not convert document",
                    );
                    return;
                };
                send_stream(stream, &pdf, kind, req.header("range"))
            } else {
                send_stream(stream, p, kind, req.header("range"))
            }
        }
        // A document with no pages: the words the service read of it,
        // never its bytes.
        scour_preview::Shape::Nothing if scour_preview::office::is_document(p) => {
            match call(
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
            }
        }
        // 415 rather than 404: the file is there, and cannot be shown.
        scour_preview::Shape::Nothing => {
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

/// A document's words as the service read them, framed as a text file's head.
/// The listing's one sheet as entries — name, size, date, and whether it is
/// a folder, which the listing says in bold — and whether it was cut.
fn entries_json(flow: &scour_flow::Flow) -> serde_json::Value {
    let sheet = flow.blocks.iter().find_map(|b| match b {
        scour_flow::Block::Sheet(s) => Some(s),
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

fn send_words(stream: &mut TcpStream, look: &scour_preview::Look) -> std::io::Result<bool> {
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
    flow: &scour_flow::Flow,
    locale: &scour_flow::Locale,
    marks: &scour_flow::Marks,
) -> std::io::Result<()> {
    let page = scour_flow::html(flow, locale, marks);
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
    let near = scour_preview::text_near(p, at, line)?;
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
    let Some(len) = scour_preview::whole_len(p)? else {
        return Ok(false);
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {kind}\r\n\
         Content-Length: {len}\r\n\
         {PREVIEW_HEADERS}\r\n"
    );
    stream.write_all(head.as_bytes())?;
    scour_preview::write_span(p, 0, len, stream)?;
    stream.flush()?;
    Ok(true)
}

fn send_stream(
    stream: &mut TcpStream,
    p: &std::path::Path,
    kind: &str,
    range: Option<&str>,
) -> std::io::Result<bool> {
    let len = scour_preview::len_of(p)?;
    let asked = range.and_then(|r| scour_preview::parse_range(r, len));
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
    scour_preview::write_span(p, from, count, stream)?;
    stream.flush()?;
    Ok(true)
}
