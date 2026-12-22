//! XML Paper Specification and OpenXPS: a ZIP of fixed pages in XAML, each
//! page made an SVG — its paths as they are, its pictures carried inside it,
//! its text as the outlines of the glyphs the document's own fonts draw, so
//! a page looks as it was printed whatever fonts this machine has.

mod font;
mod geometry;
mod package;
mod page;
mod paint;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use package::Package;

/// The most pages read of one document.
const MOST_PAGES: usize = 10_000;

/// An XPS document opened: its parts, and its pages in order.
pub struct Document {
    package: Package,
    pages: Vec<PageRef>,
    /// Fonts by part, read once for every page that writes in them; None
    /// for one that could not be read.
    fonts: HashMap<String, Option<Rc<font::Font>>>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

/// A page: its part, and its size where the document says it.
#[derive(Debug, Clone)]
struct PageRef {
    part: String,
    size: Option<(f64, f64)>,
}

impl Document {
    /// The document at `path`, if it is a ZIP with fixed pages.
    pub fn open(path: &Path) -> Option<Document> {
        Document::from_package(Package::open(path)?)
    }

    /// The document in `bytes`.
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Document> {
        Document::from_package(Package::from_bytes(bytes)?)
    }

    fn from_package(mut package: Package) -> Option<Document> {
        let pages = package.pages(MOST_PAGES);
        (!pages.is_empty()).then(|| Document {
            package,
            pages: pages
                .into_iter()
                .map(|(part, size)| PageRef { part, size })
                .collect(),
            fonts: HashMap::new(),
        })
    }

    /// How many pages it has.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Whether it has none: never, for one opened.
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Page `n`, from 0, as an SVG document in CSS pixels — XPS's own unit,
    /// a 96th of an inch.
    pub fn page_svg(&mut self, n: usize) -> Option<String> {
        let page = self.pages.get(n)?.clone();
        page::draw(self, &page)
    }

    /// The font at `part`, read once.
    fn font(&mut self, part: &str) -> Option<Rc<font::Font>> {
        if let Some(known) = self.fonts.get(part) {
            return known.clone();
        }
        let (name, index) = match part.rsplit_once('#') {
            Some((name, index)) => (name, index.parse().unwrap_or(0)),
            None => (part, 0),
        };
        let read = self
            .package
            .read(name)
            .and_then(|bytes| font::Font::new(name, bytes, index))
            .map(Rc::new);
        self.fonts.insert(part.to_owned(), read.clone());
        read
    }
}

/// Every page of the document at `path` written into `dir` as `1.svg`,
/// `2.svg`, …; how many were written. A page that cannot be drawn is
/// written blank, so the pages after it keep their numbers.
pub fn write_pages(path: &Path, dir: &Path) -> Option<u32> {
    let mut doc = Document::open(path)?;
    let mut written = 0u32;
    for n in 0..doc.len() {
        let svg = doc
            .page_svg(n)
            .unwrap_or_else(|| page::blank(doc.pages[n].size));
        std::fs::write(dir.join(format!("{}.svg", n + 1)), svg).ok()?;
        written += 1;
    }
    Some(written)
}
