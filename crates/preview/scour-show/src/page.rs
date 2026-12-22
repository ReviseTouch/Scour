//! A file for a browser. It draws text, its own pictures, PDFs, sound and
//! video by itself, and gets those as bytes; the rest it gets as PNGs drawn
//! here, the way a window draws them.

use crate::{File, Look, pages, thumbs};
use scour_preview::Shape;
use std::path::{Path, PathBuf};

/// The most and the least a page or a picture is drawn at, a side.
const PAGE: (u32, u32, u32) = (64, 900, 2400);
const PICTURE: (u32, u32, u32) = (64, 1600, 4096);
/// The largest a desktop keeps a thumbnail.
const KEPT_MOST: u32 = 1024;

fn side(asked: Option<u32>, (least, usual, most): (u32, u32, u32)) -> u32 {
    asked.unwrap_or(usual).clamp(least, most)
}

/// How one file is sent.
#[derive(Debug, Clone)]
pub struct Sent<'a> {
    file: File<'a>,
    /// What was made to stand for it: a PDF, or a folder of pages.
    made: Option<PathBuf>,
    /// What its pages are drawn from, where they are pictures.
    pages: Option<PathBuf>,
    /// It is a picture no browser draws.
    drawn: bool,
}

/// The bytes a file is sent as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bytes {
    /// The head of it, or the stretch around a place.
    Text,
    /// This file, whole, as this type.
    Whole(&'static str),
    /// This file by range, as this type.
    Streamed(PathBuf, &'static str),
    /// Not its bytes: the words a service read of it.
    Words,
    /// It was to be made into a PDF, and none came.
    Failed,
    Nothing,
}

/// What a page builds its panel from.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// `text`, `image`, `audio`, `video`, `pdf`, `pages` or `none`.
    pub shape: String,
    pub kind: String,
    /// Its pages, when each is asked for as a picture.
    pub pages: Option<pages::DocInfo>,
}

impl<'a> Sent<'a> {
    /// How `file` is sent. May run a plugin, for seconds: made now, so one
    /// that makes no pages leaves the file as it was without it.
    pub fn of(file: File<'a>, is_dir: bool) -> Sent<'a> {
        let path = file.path;
        let mut sent = Sent {
            file,
            made: None,
            pages: None,
            drawn: false,
        };
        if is_dir {
            return sent;
        }
        sent.made = scour_preview::plugins::made(path)
            // Illustrator's is a PDF under its own name.
            .or_else(|| pages::pdf_by_another_name(path).then(|| path.to_path_buf()))
            .or_else(|| scour_preview::xps::pages(path));
        sent.pages = match &sent.made {
            Some(m) => m.is_dir().then(|| m.clone()),
            None => are_pictures(path).then(|| path.to_path_buf()),
        };
        // AVIF a browser draws; an `.hdr` or a `.dds` that is text stays text.
        sent.drawn = sent.made.is_none()
            && !scour_preview::picture::sent_whole(path)
            && scour_preview::picture::draws_this(path);
        sent
    }

    /// Its pages are asked for one at a time, as pictures.
    pub fn is_paged(&self) -> bool {
        self.pages.is_some()
    }

    /// Page `n`, counted from one, as a PNG `width` pixels across.
    pub fn page(&self, n: u32, width: Option<u32>) -> Option<Vec<u8>> {
        let drawn = pages::render_page(self.pages.as_ref()?, n.max(1), side(width, PAGE))?;
        scour_preview::pages::png(&drawn)
    }

    /// It is sent as a picture drawn here.
    pub fn is_drawn(&self) -> bool {
        self.drawn
    }

    /// That picture as a PNG. The desktop's thumbnail where it is as sharp as
    /// asked; where a system's decoder is the better one, `ask` may have it
    /// made, at the size given. `kind` is its kind's token.
    pub fn picture(
        &self,
        width: Option<u32>,
        kind: &str,
        ask: Option<&dyn Fn(u32)>,
    ) -> Option<Vec<u8>> {
        let File { name, path, .. } = self.file;
        let side = side(width, PICTURE);
        let slow = scour_preview::picture::prefers_system(path);
        let kept = || {
            let png = thumbs::cache::existing_for(name, side.min(KEPT_MOST))?;
            std::fs::read(png).ok()
        };
        (side <= KEPT_MOST || (width.is_none() && slow))
            .then(|| {
                kept().or_else(|| {
                    let ask = ask.filter(|_| {
                        slow && !thumbs::native::available()
                            && !thumbs::cache::failure(name).is_file()
                            && thumbs::may(name, kind)
                    })?;
                    ask(side.min(KEPT_MOST));
                    kept()
                })
            })
            .flatten()
            .or_else(|| {
                scour_preview::picture::draw(path, side).and_then(|d| scour_preview::pages::png(&d))
            })
    }

    /// What it is shown as, given what the service said: it runs no plugin
    /// and draws no picture, so it does not know of either.
    pub fn shown(&self, look: &Look) -> Shown {
        let pages = self
            .pages
            .as_ref()
            .and_then(|_| pages::prepare(self.file.path))
            .map(|doc| doc.info);
        let (shape, kind) = if pages.is_some() {
            ("pages", "image/png")
        } else if self.made.is_some() {
            ("pdf", "application/pdf")
        } else if self.drawn {
            ("image", "image/png")
        } else {
            (look.shape.as_str(), look.kind.as_str())
        };
        Shown {
            shape: shape.to_owned(),
            kind: kind.to_owned(),
            pages,
        }
    }

    /// The bytes it is sent as. May convert an Office document, for seconds.
    pub fn bytes(&self, is_dir: bool) -> Bytes {
        let path = self.file.path;
        if let Some(pdf) = self.made.as_ref().filter(|m| m.is_file()) {
            return Bytes::Streamed(pdf.clone(), "application/pdf");
        }
        match scour_preview::shape_of(path, is_dir) {
            Shape::Text => Bytes::Text,
            Shape::Whole(kind) => Bytes::Whole(kind),
            Shape::Streamed(kind) if scour_preview::office::is_office(path) => {
                scour_preview::office::to_pdf(path)
                    .map_or(Bytes::Failed, |pdf| Bytes::Streamed(pdf, kind))
            }
            Shape::Streamed(kind) => Bytes::Streamed(path.to_path_buf(), kind),
            Shape::Nothing if scour_preview::office::is_document(path) => Bytes::Words,
            Shape::Nothing => Bytes::Nothing,
        }
    }

    /// A picture of it is kept already, or the system makes one now.
    pub fn has_picture(&self) -> bool {
        crate::picture::best(self.file, false, 512).is_some()
    }

    /// Whether a picture can stand where the browser fails to draw the file;
    /// `kind` is its kind's token.
    pub fn has_stand_in(&self, kind: &str) -> bool {
        crate::tile::is_kept(self.file, kind)
            || (kind == "video" && crate::picture::frame(self.file.path, 64).is_some())
            || (thumbs::native::available() && !thumbs::never_for(kind))
    }
}

/// Pages that are pictures: a TIFF of several, a DjVu.
fn are_pictures(path: &Path) -> bool {
    use scour_preview::{djvu, pages};
    (pages::is_tiff(path) && pages::tiff_is_paged(path))
        || (djvu::is_djvu(path) && djvu::can_draw())
}
