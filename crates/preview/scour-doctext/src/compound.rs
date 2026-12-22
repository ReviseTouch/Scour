//! A compound file (OLE2) no reader is named for: a Visio drawing without a
//! picture of itself, a Publisher publication, a Windows installer, a Hangul
//! document, an Office document under another name, and any other by what it
//! says of itself and what can be seen in its streams.

mod hangul;
mod installer;
mod visio;

use std::io::Cursor;

use office_oxide::cfb::oleps;
use scour_extract::compound::{COMPOUND, Compound, property};
use scour_flow::{Flow, Said};

use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::{Facts, said};
use crate::raw;

type File<'a> = Compound<Cursor<&'a [u8]>>;

/// A stream is read no further, and all of them together.
const MOST: usize = 32 << 20;

/// The Office documents a compound file is, by the stream only they have.
const OFFICE: &[(&str, &str)] = &[
    ("WordDocument", "doc"),
    ("Workbook", "xls"),
    ("Book", "xls"),
    ("PowerPoint Document", "ppt"),
    ("__properties_version1.0", "msg"),
];

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    if !b.head().starts_with(&COMPOUND) {
        return None;
    }
    let Some(mut file) = Compound::open(Cursor::new(b.head())) else {
        return Some(Err("no directory in it".into()));
    };
    let has = |file: &File, name: &str| file.entries().iter().any(|e| e.name == name);
    for (stream, extension) in OFFICE {
        if has(&file, stream)
            && let Ok(flow) = crate::flow::flow(b.head(), extension)
        {
            return Some(Ok(flow));
        }
    }
    let mut out = Builder::default();
    if installer::is(&file) {
        installer::draw(&mut file, &mut out);
    } else if has(&file, "VisioDocument") {
        about(&mut file, &said("Visio drawing"), &mut out);
        visio::draw(&mut file, &mut out);
    } else if has(&file, "Quill") {
        about(&mut file, &said("Publisher publication"), &mut out);
        within(
            &mut file,
            &["CONTENTS", "EscherStm", "EscherDelayStm"],
            &mut out,
        );
    } else if hangul::is(&mut file) {
        about(&mut file, &said("Hangul document"), &mut out);
        hangul::draw(&mut file, &mut out);
    } else {
        about(&mut file, &said("Compound file (OLE)"), &mut out);
        within(&mut file, &[], &mut out);
        raw::first(b, &mut out);
    }
    Some(Ok(out.finish()))
}

/// What a document's properties say of it, under its title.
fn about(file: &mut File, what: &Said, out: &mut Builder) {
    let summary = file
        .stream("\u{5}SummaryInformation", MOST)
        .unwrap_or_default();
    let more = file
        .stream("\u{5}DocumentSummaryInformation", MOST)
        .unwrap_or_default();
    let p = oleps::parse_summary_information(&summary).unwrap_or_default();
    let d = oleps::parse_document_summary_information(&more).unwrap_or_default();
    let clean = |s: Option<String>| s.unwrap_or_default().trim_matches(['\0', ' ']).to_owned();
    crate::program::title(out, &clean(p.title), what);
    let mut f = Facts::default();
    f.put("Subject", clean(p.subject));
    f.put("Author", clean(p.author));
    f.put("Organisation", clean(d.company));
    f.put("Keywords", clean(p.keywords));
    f.put("Comment", clean(p.comments));
    f.put("Created", when(p.created));
    f.put("Changed", when(p.modified));
    f.put("Changed by", clean(p.last_author));
    let maker = made_with(&summary).or_else(|| kind_of(&file.stream("\u{1}CompObj", 1024)?));
    f.put("Made with", maker.unwrap_or_default());
    f.draw(out);
}

/// `2026-12-22T10:00:00Z` as the other readers write a time.
fn when(iso: Option<String>) -> String {
    iso.map(|s| s.replace('T', " ").replace('Z', " UTC"))
        .unwrap_or_default()
}

/// The program that wrote it.
fn made_with(summary: &[u8]) -> Option<String> {
    let (30, value) = property(summary, 18)? else {
        return None;
    };
    counted(value)
}

/// The kind of document its program calls it, which names the program.
fn kind_of(object: &[u8]) -> Option<String> {
    counted(object.get(28..)?)
}

/// A text after its length, to its NUL.
fn counted(b: &[u8]) -> Option<String> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let text = b.get(4..)?.get(..n.min(256))?;
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    (end > 0).then(|| scour_extract::cp1252_decode(&text[..end]))
}

/// The pictures and the words in the streams `named`, or in all of them:
/// a stream is whole only once its sectors are put together.
fn within(file: &mut File, named: &[&str], out: &mut Builder) {
    let mut all = Vec::new();
    for e in file.entries().to_vec().iter().skip(1) {
        let asked = named.is_empty() || named.contains(&e.name.as_str());
        if !e.folder && asked && all.len() < MOST {
            all.extend(file.read(e, MOST - all.len()));
            // So that no word runs from one stream into the next.
            all.extend([0; 4]);
        }
    }
    raw::within(&Ends::whole(&all), out);
}

#[cfg(test)]
mod tests;
