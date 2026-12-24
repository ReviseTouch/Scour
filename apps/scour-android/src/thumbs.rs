//! Pictures of found files for their rows: an image, a video's frame, a
//! record's cover, a document's first page — made by the system's own
//! readers (`scour_device::picture_of`, `pdf_page`) on one thread, one at a
//! time, the latest asked first, and kept for the next query that finds the
//! same file. A row shows its kind's icon until its picture comes.

use scour_core::{Hit, Kind};
use scour_device::{Media, Picture};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The edge of a row's picture, in pixels: 44 logical pixels at three to one.
const EDGE: u32 = 144;
/// Pictures kept; past this many the oldest go.
const KEEP: usize = 400;
/// Asked and not made yet; past this many the oldest asks go.
const WAITING: usize = 80;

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
        _ if ext == "svg" || scour_preview::picture::draws(Path::new(&hit.path)) => {
            Some(From::Media(Media::Image))
        }
        _ => None,
    }
}

/// Pure-Rust picture decoder used immediately when Android's system decoder
/// lacks a codec (JPEG XL, PSD, SVG/SVGZ, EXR, HDR, RAW, metafiles, etc.).
pub(crate) fn fallback_picture(path: &Path, edge: u32) -> Option<Picture> {
    let page = scour_preview::picture::draw(path, edge).or_else(|| {
        let svg = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        svg.then(|| scour_preview::pages::svg_fitting(path, edge))
            .flatten()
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
    let f = scour_media::first_frame(path, edge)?;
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
        From::Media(Media::Image) => {
            scour_device::picture_of(path, Media::Image, edge)
                .or_else(|| fallback_picture(path, edge))
        }
        From::Media(Media::Video) => {
            scour_device::picture_of(path, Media::Video, edge)
                .or_else(|| fallback_video_frame(path, edge))
        }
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
                RUNNING.store(false, Ordering::SeqCst);
                // Asked between the last pop and the store: go on.
                if QUEUE.lock().is_ok_and(|q| !q.is_empty())
                    && !RUNNING.swap(true, Ordering::SeqCst)
                {
                    continue;
                }
                return;
            };
            let picture = make(&path, from, EDGE);
            done(path, picture);
        }
    });
}
