//! Pictures of found files for their rows: an image, a video's frame, a
//! record's cover, a document's first page — made by the system's own
//! readers (`scour_device::picture_of`, `pdf_page`) on one thread, one at a
//! time, the latest asked first, and kept for the next query that finds the
//! same file. A row shows its kind's icon until its picture comes.
//!
//! What was made is also kept on disk, in the app's cache, as small WebPs
//! (`scour_show::thumbs::kept`): the next start reads it back rather than asking
//! the system to make it again. A file changed is made again; past
//! [`KEPT_CAP`] the pictures read least lately go.

use scour_core::{Hit, Kind};
use scour_device::{Media, Picture};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The edge of a row's picture, in pixels: 44 logical pixels at three to one.
const EDGE: u32 = 144;
/// Pictures kept; past this many the oldest go. 81 KiB each: 400 could
/// hold 32 MiB of a phone's memory for rows long scrolled past.
const KEEP: usize = 96;
/// Asked and not made yet; past this many the oldest asks go.
const WAITING: usize = 80;
/// The room the pictures kept on disk may take: about ten thousand of them,
/// four or five kilobytes each.
#[cfg(target_os = "android")]
const KEPT_CAP: u64 = 48 << 20;

/// What a file's picture is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    Media(Media),
    Pdf,
}

/// Which reader makes a picture of `hit`, if any does.
pub(crate) fn from(hit: &Hit) -> Option<From> {
    if hit.is_dir {
        return None;
    }
    let ext = Path::new(&hit.path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match hit.kind {
        Kind::Image => Some(From::Media(Media::Image)),
        Kind::Video => Some(From::Media(Media::Video)),
        Kind::Audio => Some(From::Media(Media::Audio)),
        _ if ext == "pdf" => Some(From::Pdf),
        _ if ext == "svg" || scour_show::drawn::draws(Path::new(&hit.path)) => {
            Some(From::Media(Media::Image))
        }
        _ => None,
    }
}

/// Pure-Rust picture decoder used immediately when Android's system decoder
/// lacks a codec (JPEG XL, PSD, SVG/SVGZ, EXR, HDR, RAW, metafiles, etc.).
pub(crate) fn fallback_picture(path: &Path, edge: u32) -> Option<Picture> {
    let page = scour_show::drawn::draw(path, edge).or_else(|| {
        let svg = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        svg.then(|| scour_show::svg_fitting(path, edge)).flatten()
    })?;
    Some(Picture {
        width: page.width,
        height: page.height,
        rgba: page.rgba,
    })
}

/// Pure-Rust first-frame video decoder used immediately when Android's
/// `MediaMetadataRetriever` cannot read the container or codec.
pub(crate) fn fallback_video_frame(path: &Path, edge: u32) -> Option<Picture> {
    let f = scour_show::media::first_frame(path, edge)?;
    Some(Picture {
        width: f.width,
        height: f.height,
        rgba: f.rgba,
    })
}

/// A picture made by `from`, `edge` pixels on its longer side: system decoder
/// first, pure-Rust decoder immediately on failure.
pub(crate) fn make(path: &Path, from: From, edge: u32) -> Option<Picture> {
    match from {
        From::Media(Media::Image) => scour_device::picture_of(path, Media::Image, edge)
            .or_else(|| fallback_picture(path, edge)),
        From::Media(Media::Video) => scour_device::picture_of(path, Media::Video, edge)
            .or_else(|| fallback_video_frame(path, edge)),
        From::Media(Media::Audio) => scour_device::picture_of(path, Media::Audio, edge),
        // A page is taller than a row's square, and its head is what says
        // what it is: the top of it, as wide as it is.
        From::Pdf => scour_device::pdf_page(path, 0, edge).map(|mut p| {
            let rows = p.height.min(p.width);
            p.rgba.truncate((p.width * rows * 4) as usize);
            p.height = rows;
            p
        }),
    }
}

/// The store on disk, opened at its first use.
#[cfg(target_os = "android")]
fn kept() -> &'static scour_show::thumbs::kept::Kept {
    static KEPT: std::sync::OnceLock<scour_show::thumbs::kept::Kept> = std::sync::OnceLock::new();
    KEPT.get_or_init(|| {
        scour_show::thumbs::kept::Kept::new(scour_device::cache().join("thumbs"), KEPT_CAP)
    })
}

/// The picture kept of `path` as the file is now; else made, and kept.
#[cfg(target_os = "android")]
fn kept_or_made(path: &Path, from: From) -> Option<Picture> {
    use scour_show::thumbs::kept::Found;
    let Ok(meta) = std::fs::metadata(path) else {
        return make(path, from, EDGE);
    };
    let size = meta.len();
    let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    match kept().get(path, size, modified) {
        Found::Picture(bytes) => {
            if let Some(p) = scour_device::unwebp(&bytes) {
                READ_BACK.fetch_add(1, Ordering::Relaxed);
                return Some(p);
            }
        }
        Found::Failed => return None,
        Found::Missing => {}
    }
    MADE.fetch_add(1, Ordering::Relaxed);
    let picture = make(path, from, EDGE);
    match &picture {
        Some(p) => {
            if let Some(bytes) = scour_device::webp(p) {
                kept().put(path, size, modified, &bytes);
            }
        }
        None => kept().failed(path, size, modified),
    }
    picture
}

/// Pictures read back from the store, and made, since the queue last ran
/// dry: in the log, so what the store saves can be seen.
#[cfg(target_os = "android")]
static READ_BACK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(target_os = "android")]
static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_os = "android")]
fn tell_kept() {
    let read = READ_BACK.swap(0, Ordering::Relaxed);
    let made = MADE.swap(0, Ordering::Relaxed);
    if read + made > 0 {
        eprintln!("scour: pictures: {read} read back from the store, {made} made");
    }
    // The system's thumbnails leave bitmaps of their own behind, 10 MB
    // after a screen of photos, that a Java heap of 4 MB would not collect
    // for a long while.
    if made > 0 {
        scour_device::collect();
    }
}

#[cfg(not(target_os = "android"))]
fn tell_kept() {}

/// Off the phone nothing is kept: the snapshots make what they show.
#[cfg(not(target_os = "android"))]
fn kept_or_made(path: &Path, from: From) -> Option<Picture> {
    make(path, from, EDGE)
}

/// A picture as the window draws it.
pub(crate) fn image(p: &Picture) -> Image {
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p.rgba, p.width, p.height);
    Image::from_rgba8(buffer)
}

/// The pictures made, by path, and what was asked: on the window's thread.
#[derive(Default)]
pub(crate) struct Thumbs {
    made: HashMap<String, Image>,
    order: Vec<String>,
    asked: HashSet<String>,
}

impl Thumbs {
    pub fn get(&self, path: &str) -> Option<Image> {
        self.made.get(path).filter(|i| i.size().width > 0).cloned()
    }

    /// The files of `hits` with no picture yet and one to be made, marked
    /// asked so a second query does not ask again.
    pub fn wanted(&mut self, hits: &[Hit]) -> Vec<(PathBuf, From)> {
        let mut out = Vec::new();
        for h in hits {
            if self.made.contains_key(&h.path) || self.asked.contains(&h.path) {
                continue;
            }
            if let Some(f) = from(h) {
                self.asked.insert(h.path.clone());
                out.push((PathBuf::from(&h.path), f));
            }
        }
        out
    }

    pub fn put(&mut self, path: String, image: Image) {
        self.asked.remove(&path);
        if self.made.insert(path.clone(), image).is_none() {
            self.order.push(path);
        }
        if self.order.len() > KEEP {
            let gone: Vec<String> = self.order.drain(..KEEP / 4).collect();
            for g in gone {
                self.made.remove(&g);
            }
        }
    }

    /// Every picture let go of but what the rows on the screen hold: the
    /// app is out of sight. What could not be pictured stays known.
    #[cfg(target_os = "android")]
    pub fn let_go(&mut self) {
        self.made.retain(|_, i| i.size().width == 0);
        self.order.clear();
    }

    /// A file that could not be pictured: not asked again until the app
    /// starts again.
    pub fn failed(&mut self, path: &str) {
        self.asked.remove(path);
        self.made.insert(path.to_owned(), Image::default());
    }
}

static QUEUE: Mutex<Vec<(PathBuf, From)>> = Mutex::new(Vec::new());
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Makes the pictures of `wanted` on the pictures' thread; `done` gets each
/// as it is made, or `None` when it cannot be.
pub(crate) fn ask(
    wanted: Vec<(PathBuf, From)>,
    done: impl Fn(PathBuf, Option<Picture>) + Send + Sync + 'static,
) {
    if wanted.is_empty() {
        return;
    }
    {
        let Ok(mut q) = QUEUE.lock() else { return };
        // The rows nearest the query are last in the list and drawn lowest:
        // asked last, made first.
        q.extend(wanted);
        let over = q.len().saturating_sub(WAITING);
        q.drain(..over);
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        loop {
            let next = QUEUE.lock().ok().and_then(|mut q| q.pop());
            let Some((path, from)) = next else {
                tell_kept();
                RUNNING.store(false, Ordering::SeqCst);
                // Asked between the last pop and the store: go on.
                if QUEUE.lock().is_ok_and(|q| !q.is_empty())
                    && !RUNNING.swap(true, Ordering::SeqCst)
                {
                    continue;
                }
                return;
            };
            let picture = kept_or_made(&path, from);
            done(path, picture);
        }
    });
}
