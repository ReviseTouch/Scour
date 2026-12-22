//! Cross-platform multi-page PDF and Office document rendering into RGBA pixels.
//! Uses `CoreGraphics` on macOS, `Windows.Data.Pdf` on Windows, and Poppler
//! (`pdftoppm`), MuPDF (`mutool`), or Ghostscript (`gs`) on Linux/Unix.

use std::path::{Path, PathBuf};
use std::process::Command;

pub use crate::ppm::PageImage;

/// Page count and first-page height/width aspect ratio of a document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocInfo {
    pub pages: u32,
    pub aspect: f32,
}

/// A document ready to be rendered page by page.
#[derive(Debug, Clone)]
pub struct PreparedDoc {
    /// What its pages are drawn from: a PDF, a TIFF of several pages, or a
    /// folder of a plugin's SVG pages (`pages`). Handed back to
    /// [`render_page`] as it is.
    pub source: PathBuf,
    pub info: DocInfo,
}

/// Whether `path` can be previewed as a scrollable multi-page document: a
/// PDF, a TIFF of several pages, a file a plugin makes pages of (`plugins`),
/// an XPS (`xps`), a DjVu where DjVuLibre is (`djvu`), an Office document
/// where a converter is. Reads the plugins folder: for a face, never the
/// service.
pub fn is_paged(path: &Path) -> bool {
    if crate::pages::is_tiff(path) {
        return crate::pages::tiff_is_paged(path);
    }
    let plugins = crate::plugins::for_path(path);
    // SVG pages need nothing more of the machine; a PDF needs its renderer.
    if plugins
        .iter()
        .any(|p| p.output == crate::plugins::Output::Svg)
    {
        return true;
    }
    if plugins.is_empty() && crate::xps::is_xps(path) {
        return true;
    }
    if plugins.is_empty() && crate::djvu::is_djvu(path) {
        return crate::djvu::can_draw();
    }
    if is_pdf(path) || !plugins.is_empty() {
        return has_pdf_renderer();
    }
    crate::office::is_office(path) && crate::office::can_convert() && has_pdf_renderer()
}

/// What `path`'s pages are drawn from: itself (a PDF, a TIFF, a DjVu), a
/// plugin's PDF or SVG pages, an XPS's pages written as SVG, or the Office
/// converter's PDF. May run a program for seconds: off the drawing thread,
/// and for a face, never the service.
pub fn source_of(path: &Path) -> Option<PathBuf> {
    if is_pdf(path) || crate::pages::is_tiff(path) || crate::djvu::is_djvu(path) {
        return std::fs::metadata(path)
            .ok()?
            .is_file()
            .then(|| path.to_path_buf());
    }
    if !crate::plugins::for_path(path).is_empty() {
        return crate::plugins::made(path);
    }
    if crate::xps::is_xps(path) {
        return crate::xps::pages(path);
    }
    if crate::office::is_office(path) {
        return crate::office::to_pdf(path);
    }
    None
}

/// Prepare a document's pages and return their count and aspect ratio.
pub fn prepare(path: &Path) -> Option<PreparedDoc> {
    let source = source_of(path)?;
    let info = if source.is_dir() {
        crate::pages::svg_info(&source)?
    } else if crate::pages::is_tiff(&source) {
        crate::pages::tiff_info(&source)?
    } else if crate::djvu::is_djvu(&source) {
        crate::djvu::info(&source)?
    } else {
        inspect_pdf(&source)?
    };
    Some(PreparedDoc { source, info })
}

/// Render 1-based `page` of a prepared document's source at `width_px` into
/// straight RGBA.
pub fn render_page(source: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    if source.is_dir() {
        return crate::pages::svg_page(source, page, width_px);
    }
    if crate::pages::is_tiff(source) {
        return crate::pages::tiff_page(source, page, width_px);
    }
    if crate::djvu::is_djvu(source) {
        return crate::djvu::render_page(source, page, width_px);
    }
    let pdf = source;
    #[cfg(target_os = "macos")]
    if let Some(img) = crate::pdf_macos::render_page(pdf, page, width_px) {
        return Some(img);
    }
    #[cfg(windows)]
    if let Some(img) = crate::pdf_win::render_page(pdf, page, width_px) {
        return Some(img);
    }
    render_via_pdftoppm(pdf, page, width_px)
        .or_else(|| render_via_mutool(pdf, page, width_px))
        .or_else(|| render_via_gs(pdf, page, width_px))
}

fn inspect_pdf(pdf: &Path) -> Option<DocInfo> {
    #[cfg(target_os = "macos")]
    if let Some(info) = crate::pdf_macos::inspect(pdf) {
        return Some(info);
    }
    #[cfg(windows)]
    if let Some(info) = crate::pdf_win::inspect(pdf) {
        return Some(info);
    }
    inspect_via_pdfinfo(pdf)
        .or_else(|| inspect_via_mutool(pdf))
        .or_else(|| inspect_via_gs(pdf))
}

fn has_pdf_renderer() -> bool {
    pdf_renderer().is_some()
}

/// What draws a PDF's pages here, by name: the system's own, or the first of
/// Poppler, MuPDF and Ghostscript found on the path.
pub fn pdf_renderer() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        return Some("CoreGraphics");
    }
    if cfg!(windows) {
        return Some("Windows.Data.Pdf");
    }
    [
        ("pdftoppm", "Poppler"),
        ("mutool", "MuPDF"),
        ("gs", "Ghostscript"),
    ]
    .into_iter()
    .find(|(bin, _)| crate::find_on_path(bin).is_some())
    .map(|(_, name)| name)
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        || pdf_by_another_name(path)
}

/// A PDF under another name, drawn as its pages: Illustrator's document
/// since version 9 is one, its own data kept inside it. An older one,
/// PostScript, is not, and is drawn from the preview it keeps (`picture`).
pub fn pdf_by_another_name(path: &Path) -> bool {
    use std::io::Read;
    let named = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ai") || e.eq_ignore_ascii_case("ait"));
    let mut head = [0u8; 5];
    named
        && crate::open_file(path)
            .and_then(|mut f| f.read_exact(&mut head))
            .is_ok()
        && &head == b"%PDF-"
}

const INFO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const RENDER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const MAX_INFO_STDOUT: usize = 1 << 20;
const MAX_PPM_STDOUT: usize = 64 << 20;

fn inspect_via_pdfinfo(pdf: &Path) -> Option<DocInfo> {
    let bin = crate::find_on_path("pdfinfo")?;
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(cmd.arg(pdf), INFO_TIMEOUT, MAX_INFO_STDOUT)?;
    parse_pdfinfo(&String::from_utf8_lossy(&out))
}

fn inspect_via_mutool(pdf: &Path) -> Option<DocInfo> {
    let bin = crate::find_on_path("mutool")?;
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args(["info", "-M"]).arg(pdf),
        INFO_TIMEOUT,
        MAX_INFO_STDOUT,
    )?;
    parse_mutool_info(&String::from_utf8_lossy(&out))
}

fn inspect_via_gs(pdf: &Path) -> Option<DocInfo> {
    let first = render_via_gs(pdf, 1, 240)?;
    let aspect = (first.height as f32 / first.width.max(1) as f32).clamp(0.25, 4.0);
    // Count pages via Ghostscript's `pdfpagecount` under `-dSAFER`.
    let bin = crate::find_on_path("gs")?;
    let pdf_str = pdf.to_str()?;
    let permit = format!("--permit-file-read={pdf_str}");
    let pdf_arg = format!("-sPDFFile={pdf_str}");
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args([
            "-q",
            "-dNODISPLAY",
            "-dSAFER",
            permit.as_str(),
            pdf_arg.as_str(),
            "-c",
            "PDFFile (r) file runpdfbegin pdfpagecount = quit",
        ]),
        INFO_TIMEOUT,
        MAX_INFO_STDOUT,
    );
    let pages = out
        .and_then(|o| String::from_utf8_lossy(&o).trim().parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    Some(DocInfo { pages, aspect })
}

fn parse_pdfinfo(text: &str) -> Option<DocInfo> {
    let mut pages = 0u32;
    let mut aspect = 1.414f32;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Pages:") {
            pages = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("Page size:") {
            let nums: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|w| w.parse::<f32>().ok())
                .collect();
            if nums.len() >= 2 && nums[0] > 1.0 && nums[1] > 1.0 {
                aspect = (nums[1] / nums[0]).clamp(0.25, 4.0);
            }
        }
    }
    (pages > 0).then_some(DocInfo { pages, aspect })
}

fn parse_mutool_info(text: &str) -> Option<DocInfo> {
    let mut pages = 0u32;
    let mut aspect = 1.414f32;
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("Pages:") {
            pages = rest.trim().parse().unwrap_or(0);
        } else if line.contains('[')
            && line.contains(']')
            && let Some(start) = line.find('[')
            && let Some(end) = line[start..].find(']')
        {
            let nums: Vec<f32> = line[start + 1..start + end]
                .split_whitespace()
                .filter_map(|w| w.parse::<f32>().ok())
                .collect();
            if nums.len() >= 4 {
                let w = (nums[2] - nums[0]).abs();
                let h = (nums[3] - nums[1]).abs();
                if w > 1.0 && h > 1.0 {
                    aspect = (h / w).clamp(0.25, 4.0);
                }
            }
        }
    }
    (pages > 0).then_some(DocInfo { pages, aspect })
}

fn render_via_pdftoppm(pdf: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let bin = crate::find_on_path("pdftoppm")?;
    let page_s = page.max(1).to_string();
    let width_s = width_px.clamp(64, 2048).to_string();
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args(["-scale-to-x", &width_s, "-scale-to-y", "-1"])
            .args(["-f", &page_s, "-l", &page_s])
            .arg(pdf),
        RENDER_TIMEOUT,
        MAX_PPM_STDOUT,
    )?;
    crate::ppm::parse_p6(&out)
}

fn render_via_mutool(pdf: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let bin = crate::find_on_path("mutool")?;
    let page_s = page.max(1).to_string();
    let width_s = width_px.clamp(64, 2048).to_string();
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args(["draw", "-F", "ppm", "-w", &width_s, "-o", "-"])
            .arg(pdf)
            .arg(&page_s),
        RENDER_TIMEOUT,
        MAX_PPM_STDOUT,
    )?;
    crate::ppm::parse_p6(&out)
}

fn render_via_gs(pdf: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let bin = crate::find_on_path("gs")?;
    let dpi = ((width_px.clamp(64, 2048) as f32 / 8.27) * 1.0)
        .round()
        .clamp(36.0, 240.0) as u32;
    let first = format!("-dFirstPage={}", page.max(1));
    let last = format!("-dLastPage={}", page.max(1));
    let res = format!("-r{dpi}");
    let mut cmd = Command::new(bin);
    crate::office::no_window(&mut cmd);
    let out = crate::run_bounded(
        cmd.args(["-q", "-dSAFER", "-dBATCH", "-dNOPAUSE", "-sDEVICE=ppmraw"])
            .args([
                first.as_str(),
                last.as_str(),
                res.as_str(),
                "-sOutputFile=-",
            ])
            .arg(pdf),
        RENDER_TIMEOUT,
        MAX_PPM_STDOUT,
    )?;
    crate::ppm::parse_p6(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pdfinfo_and_mutool_metadata() {
        let sample =
            "Title:          Test\nPages:          8\nPage size:      595.28 x 841.89 pts (A4)\n";
        let info = parse_pdfinfo(sample).expect("valid pdfinfo");
        assert_eq!(info.pages, 8);
        assert!((info.aspect - 1.414).abs() < 0.01);

        let mu = "Pages: 3\nMediaboxes (1):\n\t1\t[ 0 0 612 792 ]\n";
        let minfo = parse_mutool_info(mu).expect("valid mutool");
        assert_eq!(minfo.pages, 3);
        assert!((minfo.aspect - (792.0 / 612.0)).abs() < 0.01);
    }
}
