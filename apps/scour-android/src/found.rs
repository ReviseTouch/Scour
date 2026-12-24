//! The files a query finds, asked of the service over its socket as every
//! face asks it, and drawn as rows above the applications: newest first, the
//! newest lowest, nearest the thumb.

use crate::FileRow;
use crate::text::Words;
use scour_client::Pool;
use scour_core::{Hit, Page, SortKey};
use scour_proto::{Request, Response};
use std::sync::{Arc, OnceLock};

/// Rows asked per page, matching the service's page cap.
pub(crate) const PAGE_ROWS: u32 = scour_page::SPAN as u32;
/// Counting cap on the first interactive page; `Request::Count` follows when capped.
pub(crate) const FIRST_CAP: u32 = 1_000;

/// The service's socket, beside the phone's other files.
pub(crate) fn socket() -> String {
    scour_device::home()
        .join("scourd.sock")
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn pool() -> Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(Pool::new(socket(), 2)))
        .clone()
}

/// What the service answered: the files, how many there are, and whether
/// it is still reading files for a `content:` term — asked again, it has
/// found more.
pub(crate) struct Answer {
    pub hits: Vec<Hit>,
    pub total: u64,
    /// `total` stopped counting: there are more.
    pub capped: bool,
    /// What the search cost the service.
    pub took_us: u64,
    /// What the whole system holds besides one's own files, while only
    /// those are searched.
    pub elsewhere: Option<scour_core::Elsewhere>,
    pub reading: bool,
    /// Files read for it so far, and how far the reading is.
    pub files_read: u64,
    pub stage: Option<scour_core::ReadingStage>,
    /// The service answered: none found is an answer, no service is not.
    pub answered: bool,
}

/// The order asked for, by the settings' word: the newest first, by name,
/// the biggest first.
pub(crate) fn order(sort: &str) -> (SortKey, bool) {
    match sort {
        "name" => (SortKey::Name, false),
        "size" => (SortKey::Size, true),
        _ => (SortKey::Modified, true),
    }
}

/// Asks for one page of `query`'s files on a worker thread.
pub(crate) fn ask_page(
    query: String,
    sort: String,
    offset: u32,
    limit: u32,
    count_cap: u32,
    done: impl FnOnce(Answer) + Send + 'static,
) {
    std::thread::spawn(move || {
        done(search(&query, &sort, offset, limit, count_cap));
    });
}

/// What a reading never opens, as the engine passes it by on every face
/// (`scour_engine` `files_of`, `class_of`): folders and pictures. Left out of
/// a `content:` query as it is sent, the files it counts as read are the
/// files it can read; the rows are the same, as neither holds the words.
const UNREAD: &str = "file: !kind:image";

/// A `content:` query as it is sent: without what its reading never opens.
/// Any other as it is — a lone `!content:` too, which names no files to
/// read. The query typed, shown and remembered is unchanged.
pub(crate) fn readable(query: &str) -> String {
    let reads = scour_ui::lens::terms(query)
        .iter()
        .any(|t| t.field == Some("content") && !t.not && !t.value.trim().is_empty());
    if reads {
        format!("{} {UNREAD}", query.trim_end())
    } else {
        query.to_owned()
    }
}

/// The first `rows` files of `query`: the system's file chooser takes more
/// than a page of them.
#[cfg(target_os = "android")]
pub(crate) fn search_up_to(query: &str, sort: &str, rows: u32) -> Answer {
    search(query, sort, 0, rows, FIRST_CAP)
}

/// One page of `query`, answered on this thread.
pub(crate) fn search(query: &str, sort: &str, offset: u32, limit: u32, count_cap: u32) -> Answer {
    let (sort, descending) = order(sort);
    let request = Request::Search {
        query: readable(query),
        sort,
        descending,
        page: Page {
            offset,
            limit,
            count_cap,
        },
    };
    match pool().call(request) {
        Ok(Response::Search(r)) => Answer {
            reading: r
                .reading
                .is_some_and(|g| g.stage == scour_core::ReadingStage::Running),
            files_read: r.reading.map_or(0, |g| g.files),
            stage: r.reading.map(|g| g.stage),
            hits: r.hits,
            total: r.total,
            capped: r.capped,
            took_us: r.took_us,
            elsewhere: r.elsewhere,
            answered: true,
        },
        _ => Answer {
            hits: Vec::new(),
            total: 0,
            capped: false,
            took_us: 0,
            elsewhere: None,
            reading: false,
            files_read: 0,
            stage: None,
            answered: false,
        },
    }
}

/// Exact count up to `cap` for a query whose first page hit `FIRST_CAP`.
pub(crate) fn count(query: &str, cap: u32) -> Option<(u64, bool)> {
    match pool().call(Request::Count {
        query: readable(query),
        cap,
    }) {
        Ok(Response::Count { total, capped, .. }) => Some((total, capped)),
        _ => None,
    }
}

/// How many files the rest of a `content:` query names: what its reading
/// has to read. The words inside files are taken out; nothing left, every
/// file is a candidate.
pub(crate) fn candidates(query: &str) -> Option<u64> {
    let rest = scour_query::without(query, &["content"])?;
    match pool().call(Request::Count {
        query: format!("{} {UNREAD}", rest.trim()).trim().to_owned(),
        cap: u32::MAX,
    }) {
        Ok(Response::Count { total, .. }) => Some(total),
        _ => None,
    }
}

/// The reading of the last `content:` query goes on where it stopped.
pub(crate) fn read_on() {
    let _ = pool().call(Request::Reread { from_start: false });
}

/// The service's state: what the index holds, whether a scan runs.
pub(crate) fn status() -> Option<scour_core::Status> {
    match pool().call(Request::Status {}) {
        Ok(Response::Status(s)) => Some(s),
        _ => None,
    }
}

/// A folder's path with its volume said short: `Dahili/Download`, not the
/// system's whole name for the phone's storage.
pub(crate) fn short(path: &str, volumes: &[scour_device::Volume], w: &Words) -> String {
    for v in volumes {
        let root = v.path.to_string_lossy();
        if let Some(rest) = path.strip_prefix(root.as_ref())
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return format!("{}{rest}", volume_name(v, w));
        }
    }
    path.to_owned()
}

/// A disk's name, short: `Dahili`, `SD kart`, not the system's sentence.
pub(crate) fn volume_name(v: &scour_device::Volume, w: &Words) -> String {
    w.get(if v.removable { "SD card" } else { "Internal" })
}

/// How long ago `t` was, as the desktop's list says it: `2 sa önce`.
pub(crate) fn ago(now: i64, t: i64, w: &Words) -> String {
    if t <= 0 {
        return String::new();
    }
    const DAY: i64 = 86_400;
    let s = (now - t).max(0);
    let n = |v: i64| v.to_string();
    if s < 60 {
        w.with("{n} sec ago", &[("n", &n(s.max(1)))])
    } else if s < 3600 {
        w.with("{n} min ago", &[("n", &n((s + 30) / 60))])
    } else if s < DAY {
        w.with("{n} hr ago", &[("n", &n((s + 1800) / 3600))])
    } else if s < 30 * DAY {
        let d = s / DAY;
        if d == 1 {
            w.get("1 day ago")
        } else {
            w.with("{n} days ago", &[("n", &n(d))])
        }
    } else if s < 365 * DAY {
        let m = s / (30 * DAY);
        if m <= 1 {
            w.get("1 month ago")
        } else {
            w.with("{n} months ago", &[("n", &n(m))])
        }
    } else {
        w.with("{n} years ago", &[("n", &n((s / (365 * DAY)).max(1)))])
    }
}

/// A hit as a row: its name, then its folder, size and when it changed.
pub(crate) fn row(hit: &Hit, w: &Words, volumes: &[scour_device::Volume], now: i64) -> FileRow {
    let path = std::path::Path::new(&hit.path);
    let name = match scour_core::path::split_archive_member(&hit.path) {
        Some((_, inner)) => inner.rsplit('/').next().unwrap_or(inner).to_owned(),
        None => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| hit.path.clone()),
    };
    let zip_parts = scour_core::path::archive_location_parts(&hit.path);
    let archive = zip_parts.map_or("", |(z, _)| z).to_owned();
    let folder = match zip_parts {
        Some((_, inner_dir)) => inner_dir.to_owned(),
        None => short(
            &path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            volumes,
            w,
        ),
    };
    let mark = scour_ui::format::decimal_mark(if w.comma() { "tr" } else { "en" });
    let when = ago(now, hit.meta.mtime, w);
    let mut parts = Vec::new();
    if !folder.is_empty() {
        parts.push(folder);
    }
    if !hit.is_dir {
        parts.push(scour_ui::format::size(
            u64::try_from(hit.meta.size).unwrap_or(0),
            mark,
        ));
    }
    if !when.is_empty() {
        parts.push(when);
    }
    let tail = parts.join(" · ");
    let detail = if archive.is_empty() {
        tail
    } else if zip_parts.is_some_and(|(_, d)| !d.is_empty()) {
        format!(" › {tail}")
    } else if tail.is_empty() {
        String::new()
    } else {
        format!(" · {tail}")
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // Where a `content:` term found its text: the first line, as the
    // desktop's row shows it.
    let [pre, hit_1, mid, hit_2, post] = hit
        .found
        .first()
        .map(|f| line_parts(&f.text, f.at, &f.marks, BEFORE))
        .unwrap_or_default();
    FileRow {
        name: name.as_str().into(),
        archive: archive.into(),
        detail: detail.into(),
        dir: hit.is_dir,
        badge: scour_ui::format::badge_of(&name).into(),
        tint: crate::files::tint(&ext, hit.is_dir),
        chosen: false,
        fill: -1.0,
        pre: pre.into(),
        hit: hit_1.into(),
        mid: mid.into(),
        hit2: hit_2.into(),
        post: post.into(),
        thumb: crate::list::blank_image(),
        ..FileRow::default()
    }
}

/// Characters kept ahead of the first find: a phone's line is short.
const BEFORE: usize = 16;

/// A line out of a file in five parts, its first two finds marked: tabs and
/// line ends as spaces, the indent gone, and only the last `before`
/// characters ahead of the first find, so it is in sight however far into
/// the line it is. The desktop's `line_parts`, with two finds for three.
fn line_parts(text: &str, at: (u32, u32), marks: &[(u32, u32)], before: usize) -> [String; 5] {
    let tidy = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let one = [at];
    let marks: Vec<(usize, usize)> = (if marks.is_empty() { &one[..] } else { marks })
        .iter()
        .map(|&(a, l)| (a as usize, (a + l) as usize))
        .filter(|&(a, b)| a < b && text.get(a..b).is_some())
        .collect();
    let mut parts: [String; 5] = Default::default();
    if marks.is_empty() {
        parts[0] = tidy(text).trim().to_owned();
        return parts;
    }
    let mut from = 0;
    for (k, &(a, b)) in marks.iter().take(2).enumerate() {
        parts[k * 2] = tidy(&text[from..a]);
        parts[k * 2 + 1] = tidy(&text[a..b]);
        from = b;
    }
    parts[4] = tidy(&text[from..]);
    let pre = parts[0].trim_start().to_owned();
    let kept = pre.chars().count();
    parts[0] = if kept > before {
        let cut: String = pre.chars().skip(kept - before).collect();
        format!("…{}", cut.trim_start())
    } else {
        pre
    };
    parts
}

#[cfg(test)]
mod tests {
    use super::{line_parts, readable};

    #[test]
    fn a_reading_is_sent_without_folders_and_pictures() {
        assert_eq!(readable("content:x "), "content:x file: !kind:image");
        assert_eq!(
            readable("content:\"a b\" ext:pdf"),
            "content:\"a b\" ext:pdf file: !kind:image"
        );
        // Nothing read: as typed.
        assert_eq!(readable("rapor "), "rapor ");
        assert_eq!(readable("content: ext:pdf"), "content: ext:pdf");
        assert_eq!(readable("!content:x"), "!content:x");
    }

    #[test]
    fn a_line_is_cut_ahead_of_its_find() {
        let text = "\t  Bu yılın gelirler tablosu ve giderler";
        let at = text.find("gelirler").unwrap() as u32;
        let [pre, hit, mid, hit2, post] = line_parts(text, (at, 8), &[], 16);
        assert_eq!((pre.as_str(), hit.as_str()), ("Bu yılın ", "gelirler"));
        assert_eq!((mid.as_str(), hit2.as_str()), ("", ""));
        assert_eq!(post, " tablosu ve giderler");
        let long = format!("{}gelirler", "a".repeat(40));
        let [pre, ..] = line_parts(&long, (40, 8), &[], 16);
        assert_eq!(pre, format!("…{}", "a".repeat(16)));
    }
}
