//! `scour-udf-pages FILE.udf FOLDER`: a UYAP document laid out as pages, one
//! SVG a page — `FOLDER/1.svg`, `2.svg`, … — for Scour's preview to show.
//!
//! A preview plugin (Scour's `plugins`, `output = "svg"`): its own program,
//! run by the window and the page's bridge as the person who asked, never by
//! the service. It draws what a page roughly is — paragraphs, their fonts
//! and alignment, lists, tables, pictures, header, footer, page numbers —
//! quickly and without refusing; a page exactly as the editor prints it is
//! another program's work.
//!
//! ```toml
//! # <config>/scour/plugins/udf.toml
//! name       = "UDF"
//! extensions = ["udf"]
//! command    = ["scour-udf-pages", "{in}", "{out}"]
//! output     = "svg"
//! ```

mod fonts;
mod layout;
mod model;
mod svg;

use std::io::Read as _;
use std::path::Path;
use std::process::ExitCode;

/// Past this, `content.xml` is not a letter to a court.
const XML_CAP: u64 = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let [input, folder] = args.as_slice() else {
        eprintln!("usage: scour-udf-pages FILE.udf FOLDER");
        return ExitCode::from(2);
    };
    match run(Path::new(input), Path::new(folder)) {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("scour-udf-pages: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Lay `input` out into `folder`; how many pages.
fn run(input: &Path, folder: &Path) -> Result<usize, String> {
    let xml = content_xml(input)?;
    let doc = model::read(&xml)?;
    let mut fonts = fonts::Fonts::new();
    let pages = layout::pages(&doc, &mut fonts);
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for (i, p) in pages.iter().enumerate() {
        std::fs::write(folder.join(format!("{}.svg", i + 1)), svg::page(p))
            .map_err(|e| e.to_string())?;
    }
    Ok(pages.len())
}

/// The document's `content.xml`: from the ZIP a `.udf` is, or the file
/// itself where it is the XML bare.
fn content_xml(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut head = [0u8; 4];
    let got = file.read(&mut head).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    if got >= 2 && &head[..2] == b"PK" {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let entry = zip
            .by_name("content.xml")
            .map_err(|_| "no content.xml in it".to_owned())?;
        entry
            .take(XML_CAP)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
    } else {
        std::fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(XML_CAP)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

#[cfg(test)]
mod tests;
