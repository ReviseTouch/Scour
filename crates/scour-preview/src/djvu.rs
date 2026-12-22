//! DjVu documents as pages: counted and measured from their own chunks,
//! drawn by DjVuLibre's `ddjvu` where it is installed, as a PDF's pages are
//! drawn by Poppler's `pdftoppm`.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

use crate::doc::DocInfo;
use crate::ppm::PageImage;

/// The most chunks walked of one document.
const MOST_CHUNKS: usize = 100_000;

/// Whether `path` is named as a DjVu document.
pub fn is_djvu(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("djvu") || e.eq_ignore_ascii_case("djv"))
}

/// Whether this machine draws DjVu pages: DjVuLibre's `ddjvu` is on the path.
pub fn can_draw() -> bool {
    crate::find_on_path("ddjvu").is_some()
}

/// How many pages, and the first one's height over its width: from the
/// chunks of a document bundled whole, from `djvused` for one whose pages
/// lie in files of their own.
pub fn info(path: &Path) -> Option<DocInfo> {
    own_info(path).or_else(|| djvused_info(path))
}

fn own_info(path: &Path) -> Option<DocInfo> {
    let mut f = BufReader::new(crate::open_file(path).ok()?);
    let mut head = [0u8; 16];
    f.read_exact(&mut head).ok()?;
    if &head[..8] != b"AT&TFORM" {
        return None;
    }
    let end = 12 + u64::from(u32::from_be_bytes(head[8..12].try_into().ok()?));
    match &head[12..16] {
        b"DJVU" => Some(DocInfo {
            pages: 1,
            aspect: aspect(page_size(&mut f, end)?),
        }),
        b"DJVM" => {
            let mut at = 16u64;
            let mut pages = 0u32;
            let mut first = None;
            for _ in 0..MOST_CHUNKS {
                if at + 8 > end {
                    break;
                }
                f.seek(SeekFrom::Start(at)).ok()?;
                let mut c = [0u8; 12];
                if f.read_exact(&mut c[..8]).is_err() {
                    break;
                }
                let size = u64::from(u32::from_be_bytes(c[4..8].try_into().ok()?));
                if &c[..4] == b"FORM" && f.read_exact(&mut c[8..12]).is_ok() && &c[8..12] == b"DJVU"
                {
                    pages += 1;
                    if first.is_none() {
                        first = page_size(&mut f, at + 8 + size);
                    }
                }
                at += 8 + size + (size & 1);
            }
            // None bundled: the pages are files beside this one.
            (pages > 0).then(|| DocInfo {
                pages,
                aspect: first.map_or(1.294, aspect),
            })
        }
        _ => None,
    }
}

/// A page's INFO, read from where its chunks start to `end`: its width and
/// height as it is shown, turned as its flags say.
fn page_size(f: &mut BufReader<File>, end: u64) -> Option<(u16, u16)> {
    let mut at = f.stream_position().ok()?;
    for _ in 0..64 {
        if at + 8 > end {
            return None;
        }
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut c = [0u8; 8];
        f.read_exact(&mut c).ok()?;
        let size = u64::from(u32::from_be_bytes(c[4..8].try_into().ok()?));
        if &c[..4] == b"INFO" && size >= 4 {
            let mut info = [0u8; 10];
            let n = size.min(10) as usize;
            f.read_exact(&mut info[..n]).ok()?;
            let w = u16::from_be_bytes([info[0], info[1]]);
            let h = u16::from_be_bytes([info[2], info[3]]);
            // A quarter turn either way, its sides change places.
            let turned = n >= 10 && matches!(info[9] & 7, 5 | 6);
            return Some(if turned { (h, w) } else { (w, h) });
        }
        at += 8 + size + (size & 1);
    }
    None
}

fn aspect((w, h): (u16, u16)) -> f32 {
    (f32::from(h) / f32::from(w.max(1))).clamp(0.25, 4.0)
}

fn djvused_info(path: &Path) -> Option<DocInfo> {
    let bin = crate::find_on_path("djvused")?;
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args(["-e", "n; select 1; size"]).arg(path),
        std::time::Duration::from_secs(10),
        1 << 20,
    )?;
    let text = String::from_utf8_lossy(&out);
    let mut lines = text.lines();
    let pages = lines
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)?;
    let number = |key: &str, line: &str| {
        line.split_whitespace()
            .find_map(|kv| kv.strip_prefix(key))
            .and_then(|v| v.parse::<u16>().ok())
    };
    let size = lines
        .next()
        .and_then(|l| Some((number("width=", l)?, number("height=", l)?)));
    // Its pages could not be read: nothing to draw.
    size.map(|s| DocInfo {
        pages,
        aspect: aspect(s),
    })
}

/// Page `page`, from 1, `width_px` across.
pub fn render_page(path: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let bin = crate::find_on_path("ddjvu")?;
    let w = width_px.clamp(64, 2048);
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    // Fitted into a box as wide as asked and far taller than any page.
    let out = crate::run_bounded(
        cmd.arg("-format=ppm")
            .arg(format!("-page={}", page.max(1)))
            .arg(format!("-size={w}x{}", w * 16))
            .arg(path),
        std::time::Duration::from_secs(20),
        64 << 20,
    )?;
    crate::ppm::parse_p6(&out)
}

#[cfg(test)]
#[path = "djvu_tests.rs"]
mod tests;
