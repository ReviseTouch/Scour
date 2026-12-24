//! Scour as another app's file picker (docs/ANDROID.md §12): a browser's
//! upload, a mail's attachment. What the asking app takes becomes the
//! query's own terms — `kind:image`, `ext:pdf` — so the person searches as
//! anywhere else and can take them out; a tap gives the file back. Where
//! more than one may be given, taps choose and the bar's button gives them.

use crate::{Phone, State, show, with};
use scour_core::Hit;
use std::path::{Path, PathBuf};

pub(crate) struct Picking {
    pub asked: scour_device::Asked,
    /// The query the picker began with: not a search to remember.
    pub began: String,
    /// Chosen so far, in the order tapped, where more than one may be given.
    pub chosen: Vec<PathBuf>,
}

/// The extensions a phone keeps each media type under, for the types an
/// upload asks for most. Android's own table answers the rest, one
/// extension a type.
const TYPES: &[(&str, &str)] = &[
    ("application/pdf", "pdf"),
    ("application/msword", "doc"),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "docx",
    ),
    ("application/vnd.ms-excel", "xls"),
    (
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xlsx",
    ),
    ("application/vnd.ms-powerpoint", "ppt"),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pptx",
    ),
    ("application/vnd.oasis.opendocument.text", "odt"),
    ("application/vnd.oasis.opendocument.spreadsheet", "ods"),
    ("application/vnd.oasis.opendocument.presentation", "odp"),
    ("application/rtf", "rtf"),
    ("text/rtf", "rtf"),
    ("application/epub+zip", "epub"),
    ("application/zip", "zip"),
    ("application/x-zip-compressed", "zip"),
    ("application/x-7z-compressed", "7z"),
    ("application/vnd.rar", "rar"),
    ("application/x-rar-compressed", "rar"),
    ("application/x-tar", "tar"),
    ("application/gzip", "gz;tgz"),
    ("application/x-gzip", "gz;tgz"),
    ("application/json", "json"),
    ("application/xml", "xml"),
    ("text/xml", "xml"),
    ("application/vnd.android.package-archive", "apk"),
    ("text/plain", "txt"),
    ("text/csv", "csv"),
    ("text/comma-separated-values", "csv"),
    ("text/html", "html;htm"),
    ("text/markdown", "md;markdown"),
    ("text/calendar", "ics"),
    ("text/vcard", "vcf"),
    ("text/x-vcard", "vcf"),
    ("image/jpeg", "jpg;jpeg"),
    ("image/png", "png"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("image/heic", "heic"),
    ("image/heif", "heif"),
    ("image/avif", "avif"),
    ("image/bmp", "bmp"),
    ("image/tiff", "tif;tiff"),
    ("image/svg+xml", "svg"),
    ("video/mp4", "mp4"),
    ("video/quicktime", "mov"),
    ("video/webm", "webm"),
    ("video/x-matroska", "mkv"),
    ("video/3gpp", "3gp"),
    ("audio/mpeg", "mp3"),
    ("audio/mp4", "m4a"),
    ("audio/x-m4a", "m4a"),
    ("audio/aac", "aac"),
    ("audio/ogg", "ogg;oga;opus"),
    ("audio/opus", "opus"),
    ("audio/wav", "wav"),
    ("audio/x-wav", "wav"),
    ("audio/flac", "flac"),
    ("audio/amr", "amr"),
];

/// The query's terms for what the asking app takes: a whole kind as Scour
/// knows it, extensions for one type. `None` when it takes anything, or
/// names a type Scour cannot put a name to — a file left out by a guess is
/// worse than one too many shown. `known` is Android's table.
pub(crate) fn filter(types: &[String], known: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut kinds: Vec<&str> = Vec::new();
    let mut exts: Vec<String> = Vec::new();
    for t in types {
        let t = t
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let (major, minor) = t.split_once('/')?;
        let kind = match (major, minor) {
            ("image" | "vnd.android.cursor.dir", "image") | ("image", "*") => Some("image"),
            ("video" | "vnd.android.cursor.dir", "video") | ("video", "*") => Some("video"),
            ("audio" | "vnd.android.cursor.dir", "audio") | ("audio", "*") => Some("audio"),
            _ => None,
        };
        if let Some(k) = kind {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
            continue;
        }
        if minor == "*" || t == "application/octet-stream" {
            return None;
        }
        let these = TYPES
            .iter()
            .find(|(m, _)| *m == t)
            .map(|(_, e)| (*e).to_owned())
            .or_else(|| known(&t))?;
        for e in these.split(';') {
            if !exts.iter().any(|x| x == e) {
                exts.push(e.to_owned());
            }
        }
    }
    let kinds = (!kinds.is_empty()).then(|| format!("kind:{}", kinds.join(";")));
    let exts = (!exts.is_empty()).then(|| format!("ext:{}", exts.join(";")));
    match (kinds, exts) {
        (Some(k), Some(e)) => Some(format!("{k}|{e}")),
        (k, e) => k.or(e),
    }
}

/// The picker on: the request kept, the bar labelled, the query its terms.
/// Called by `setup`, before the field is drawn.
pub(crate) fn begin(w: &Phone, asked: scour_device::Asked) {
    eprintln!(
        "scour: asked to pick: {:?}, {}, {}",
        asked.types,
        if asked.many { "several" } else { "one" },
        if asked.document {
            "OPEN_DOCUMENT"
        } else {
            "GET_CONTENT"
        }
    );
    let query = filter(&asked.types, scour_device::extension_of)
        .map(|f| format!("{f} "))
        .unwrap_or_default();
    with(|s| {
        s.query.clone_from(&query);
        s.pick = Some(Picking {
            asked,
            began: query,
            chosen: Vec::new(),
        });
    });
    w.set_picking(true);
    label(w);
}

pub(crate) fn picking() -> bool {
    with(|s| s.pick.is_some()) == Some(true)
}

/// A found row drawn chosen.
pub(crate) fn chosen(s: &State, hit: &Hit) -> bool {
    s.pick
        .as_ref()
        .is_some_and(|p| p.chosen.iter().any(|c| c == Path::new(&hit.path)))
}

/// The bar's words: who asked, or how many are chosen once some are.
fn label(w: &Phone) {
    let Some((title, give, many, ready)) = with(|s| {
        let p = s.pick.as_ref()?;
        let t = &s.words;
        let title = match (p.asked.from.is_empty(), p.asked.many, p.chosen.len()) {
            (_, true, 1) => t.get("1 file chosen"),
            (_, true, n) if n > 1 => t.with("{n} files chosen", &[("n", &n.to_string())]),
            (true, false, _) => t.get("Choose a file"),
            (true, true, _) => t.get("Choose files"),
            (false, false, _) => t.with("Choose a file for {app}", &[("app", &p.asked.from)]),
            (false, true, _) => t.with("Choose files for {app}", &[("app", &p.asked.from)]),
        };
        let give = if p.asked.many {
            t.get("Choose")
        } else {
            String::new()
        };
        Some((title, give, p.asked.many, !p.chosen.is_empty()))
    })
    .flatten() else {
        return;
    };
    w.set_pick_title(title.into());
    w.set_pick_give_label(give.into());
    w.set_pick_many(many);
    w.set_pick_ready(ready);
}

/// A found file tapped, or chosen in its preview: given at once where one
/// is asked for, chosen or let go where more may be. A folder is searched
/// in, as its preview's "Search here" does.
pub(crate) fn tapped(w: &Phone, at: usize) {
    let Some(Some((hit, many))) = with(|s| Some((s.list.hit_at(at)?, s.pick.as_ref()?.asked.many)))
    else {
        return;
    };
    if hit.is_dir {
        if w.get_page() == 3 {
            crate::peek::close(w);
        }
        crate::menu_act(w, at, &hit, "search-here");
        return;
    }
    let path = PathBuf::from(&hit.path);
    if !many {
        give_these(w, &[path]);
        return;
    }
    with(|s| {
        let Some(p) = s.pick.as_mut() else { return };
        let was = p.chosen.iter().position(|c| *c == path);
        match was {
            Some(i) => {
                p.chosen.remove(i);
            }
            None => p.chosen.push(path),
        }
        s.list.choose(&hit.path, was.is_none());
    });
    if w.get_page() == 3 {
        crate::peek::close(w);
    }
    show(w);
    label(w);
}

/// The bar's button: what is chosen, given.
pub(crate) fn give(w: &Phone) {
    let chosen = with(|s| s.pick.as_ref().map(|p| p.chosen.clone()))
        .flatten()
        .unwrap_or_default();
    if !chosen.is_empty() {
        give_these(w, &chosen);
    }
}

/// The files to the asking app, the search that found them remembered as
/// opening one remembers it.
fn give_these(w: &Phone, paths: &[PathBuf]) {
    let Some((document, searched)) = with(|s| {
        let p = s.pick.as_ref();
        (
            p.is_some_and(|p| p.asked.document),
            p.is_some_and(|p| p.began.trim() != s.query.trim()),
        )
    }) else {
        return;
    };
    if searched {
        crate::past::remember(w);
    }
    // A file inside an archive is given as itself, unpacked.
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|p| crate::archive_extract::staged_open_path(&p.to_string_lossy()))
        .collect();
    if let Err(e) = scour_device::give(&paths, document) {
        eprintln!("scour: the files were not given: {e}");
        return;
    }
    eprintln!("scour: gave {} file(s)", paths.len());
    #[cfg(not(target_os = "android"))]
    let _ = slint::quit_event_loop();
}

/// × or Back: nothing given, the asking app told so.
pub(crate) fn cancel() {
    scour_device::give_nothing();
    #[cfg(not(target_os = "android"))]
    let _ = slint::quit_event_loop();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(types: &[&str]) -> Option<String> {
        let types: Vec<String> = types.iter().map(|t| (*t).to_owned()).collect();
        filter(&types, |t| {
            (t == "application/x-foo").then(|| "foo".to_owned())
        })
    }

    #[test]
    fn a_kind_is_asked_by_its_wildcard() {
        assert_eq!(f(&["image/*"]).as_deref(), Some("kind:image"));
        assert_eq!(
            f(&["video/*", "audio/*"]).as_deref(),
            Some("kind:video;audio")
        );
        assert_eq!(
            f(&["vnd.android.cursor.dir/image"]).as_deref(),
            Some("kind:image")
        );
    }

    #[test]
    fn a_type_is_asked_by_its_extensions() {
        assert_eq!(f(&["application/pdf"]).as_deref(), Some("ext:pdf"));
        assert_eq!(
            f(&["image/jpeg", "image/png", "image/jpeg"]).as_deref(),
            Some("ext:jpg;jpeg;png")
        );
        assert_eq!(f(&["Application/PDF; q=1"]).as_deref(), Some("ext:pdf"));
        assert_eq!(f(&["application/x-foo"]).as_deref(), Some("ext:foo"));
    }

    #[test]
    fn kinds_and_extensions_are_either() {
        assert_eq!(
            f(&["image/*", "application/pdf"]).as_deref(),
            Some("kind:image|ext:pdf")
        );
    }

    #[test]
    fn anything_or_an_unknown_type_filters_nothing() {
        assert_eq!(f(&[]), None);
        assert_eq!(f(&["*/*"]), None);
        assert_eq!(f(&["application/*"]), None);
        assert_eq!(f(&["text/*"]), None);
        assert_eq!(f(&["application/octet-stream"]), None);
        // One type Scour cannot name lets every file through.
        assert_eq!(f(&["application/pdf", "application/x-unknown"]), None);
        assert_eq!(f(&["nonsense"]), None);
    }
}
