//! Documents whose pages are pictures: a TIFF of several pages — a scan, a
//! fax — and the SVG pages a plugin writes (`plugins`, `output = "svg"`).
//! [`crate::doc`] hands them to a face as it hands a PDF's: a count, the
//! first page's shape, and any page drawn at the width asked. The window
//! draws them; the page's bridge serves each as a PNG ([`png`]), so the two
//! show one drawing.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::doc::DocInfo;
use crate::ppm::PageImage;

/// The most a page is drawn across, and an SVG read: past these a page is
/// not a preview.
const WIDEST: u32 = 4096;
const SVG_CAP: u64 = 16 * 1024 * 1024;
const MAX_TIFF_SIDE: u32 = 16_384;
const MAX_TIFF_RGBA: u64 = 256 << 20;

fn valid_tiff_dims(w: u32, h: u32) -> bool {
    w > 0
        && h > 0
        && w <= MAX_TIFF_SIDE
        && h <= MAX_TIFF_SIDE
        && (u64::from(w) * u64::from(h) * 4) <= MAX_TIFF_RGBA
}

/// Whether `path` is named a TIFF.
pub fn is_tiff(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("tif")
            || e.eq_ignore_ascii_case("tiff")
            || e.eq_ignore_ascii_case("geotiff")
    })
}

/// Whether a TIFF holds more than one page: its first directory names a
/// next. Three small reads, so it can be asked before anything is drawn; a
/// single page stays a picture.
pub fn tiff_is_paged(path: &Path) -> bool {
    next_after_first(path).is_some_and(|next| next != 0)
}

fn next_after_first(path: &Path) -> Option<u64> {
    let mut f = crate::open_file(path).ok()?;
    let mut head = [0u8; 16];
    f.read_exact(&mut head[..8]).ok()?;
    let le = match &head[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_of = |b: &[u8]| {
        let a = [b[0], b[1]];
        if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_of = |b: &[u8]| {
        let a = [b[0], b[1], b[2], b[3]];
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    let u64_of = |b: &[u8]| {
        let a: [u8; 8] = b[..8].try_into().unwrap_or_default();
        if le {
            u64::from_le_bytes(a)
        } else {
            u64::from_be_bytes(a)
        }
    };
    match u16_of(&head[2..4]) {
        // Classic: a 2-byte count of 12-byte entries, then a 4-byte next.
        42 => {
            let first = u32_of(&head[4..8]) as u64;
            f.seek(SeekFrom::Start(first)).ok()?;
            let mut n = [0u8; 2];
            f.read_exact(&mut n).ok()?;
            f.seek(SeekFrom::Current(u16_of(&n) as i64 * 12)).ok()?;
            let mut next = [0u8; 4];
            f.read_exact(&mut next).ok()?;
            Some(u32_of(&next) as u64)
        }
        // BigTIFF: an 8-byte count of 20-byte entries, then an 8-byte next.
        43 => {
            f.read_exact(&mut head[8..16]).ok()?;
            let first = u64_of(&head[8..16]);
            f.seek(SeekFrom::Start(first)).ok()?;
            let mut n = [0u8; 8];
            f.read_exact(&mut n).ok()?;
            f.seek(SeekFrom::Current(
                i64::try_from(u64_of(&n)).ok()?.checked_mul(20)?,
            ))
            .ok()?;
            let mut next = [0u8; 8];
            f.read_exact(&mut next).ok()?;
            Some(u64_of(&next))
        }
        _ => None,
    }
}

fn tiff_decoder(path: &Path) -> Option<tiff::decoder::Decoder<std::io::BufReader<std::fs::File>>> {
    let f = crate::open_file(path).ok()?;
    tiff::decoder::Decoder::new(std::io::BufReader::new(f)).ok()
}

/// How many pages a TIFF holds, and its first page's shape.
pub fn tiff_info(path: &Path) -> Option<DocInfo> {
    let mut d = tiff_decoder(path)?;
    let (w, h) = d.dimensions().ok()?;
    let mut pages = 1u32;
    // Directories are walked, not decoded: a hundred-page fax counts at once.
    while d.more_images() && pages < 10_000 {
        if d.next_image().is_err() {
            break;
        }
        pages += 1;
    }
    Some(DocInfo {
        pages,
        aspect: aspect_of(w, h),
    })
}

/// Page `page` (1-based) of a TIFF, `width_px` across.
pub fn tiff_page(path: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let mut d = tiff_decoder(path)?;
    if page > 1 {
        d.seek_to_image(page as usize - 1).ok()?;
    }
    let (w, h) = d.dimensions().ok()?;
    if !valid_tiff_dims(w, h) {
        return None;
    }
    let color = d.colortype().ok()?;
    let rgba = to_rgba(color, d.read_image().ok()?, w, None)?;
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    Some(scaled(img, width_px))
}

/// A TIFF held in memory, its first picture decoded — a palette's too,
/// which neither `image` nor `tiff` reads: its indices are read as a grey's
/// and coloured by its map.
pub(crate) fn tiff_bytes(bytes: &[u8]) -> Option<image::RgbaImage> {
    let grey = palette_as_grey(bytes);
    let mut d =
        tiff::decoder::Decoder::new(std::io::Cursor::new(grey.as_deref().unwrap_or(bytes))).ok()?;
    let (w, h) = d.dimensions().ok()?;
    if !valid_tiff_dims(w, h) {
        return None;
    }
    let (color, map) = match (grey.is_some(), d.colortype().ok()?) {
        (true, tiff::ColorType::Gray(bits)) => (
            tiff::ColorType::Palette(bits),
            Some(d.get_tag_u16_vec(tiff::tags::Tag::ColorMap).ok()?),
        ),
        (true, _) => return None,
        (false, color) => (color, None),
    };
    let rgba = to_rgba(color, d.read_image().ok()?, w, map.as_deref())?;
    image::RgbaImage::from_raw(w, h, rgba)
}

/// The TIFF, its first directory's palette (photometric 3) told it is a
/// grey (1); None when it is no palette's.
fn palette_as_grey(bytes: &[u8]) -> Option<Vec<u8>> {
    let le = match bytes.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let b: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
    let ifd = usize::try_from(if le {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    })
    .ok()?;
    let n = usize::from(u16_at(ifd)?);
    for k in 0..n.min(1024) {
        let at = ifd + 2 + k * 12;
        if u16_at(at)? != 262 {
            continue;
        }
        // One SHORT: its value is the entry's last four bytes' first two.
        if u16_at(at + 2)? != 3 || u16_at(at + 8)? != 3 {
            return None;
        }
        let mut out = bytes.to_vec();
        let one = if le {
            1u16.to_le_bytes()
        } else {
            1u16.to_be_bytes()
        };
        out[at + 8..at + 10].copy_from_slice(&one);
        return Some(out);
    }
    None
}

/// A row's samples of `bits` each, a row padded to a byte, as numbers.
fn unpacked(bytes: &[u8], width: u32, bits: u8) -> impl Iterator<Item = u16> + '_ {
    let per = 8 / bits as usize;
    let row = (width as usize).div_ceil(per);
    let top = (1u16 << bits) - 1;
    bytes.chunks(row).flat_map(move |r| {
        (0..width as usize).map(move |x| {
            let b = r.get(x / per).copied().unwrap_or(0);
            let shift = 8 - bits as usize * (x % per + 1);
            (b >> shift) as u16 & top
        })
    })
}

/// A decoded TIFF's samples as straight RGBA, for the colour types scans and
/// pictures use; None for the rest (floating point, CMYK with alpha, Lab).
fn to_rgba(
    color: tiff::ColorType,
    data: tiff::decoder::DecodingResult,
    width: u32,
    map: Option<&[u16]>,
) -> Option<Vec<u8>> {
    use tiff::ColorType as C;
    use tiff::decoder::DecodingResult as D;
    // Sixteen bits to eight: the high byte.
    let bytes: Vec<u8> = match data {
        D::U8(v) => v,
        D::U16(v) => v.iter().map(|s| (s >> 8) as u8).collect(),
        _ => return None,
    };
    let out = match color {
        C::Gray(8) | C::Gray(16) => bytes.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        // A bilevel scan, a row padded to a byte: `tiff` has already turned
        // WhiteIsZero round, so 1 is white.
        C::Gray(bits @ (1 | 2 | 4)) => {
            let top = (1u16 << bits) - 1;
            unpacked(&bytes, width, bits)
                .map(|v| (v * 255 / top) as u8)
                .flat_map(|g| [g, g, g, 255])
                .collect()
        }
        // The map is every red, then every green, then every blue, in
        // sixteen bits; an index past it is black.
        C::Palette(bits @ (1 | 2 | 4 | 8)) => {
            let map = map?;
            let n = 1usize << bits;
            if map.len() < 3 * n {
                return None;
            }
            let colour = |i: u16| {
                let i = usize::from(i);
                [
                    (map[i] >> 8) as u8,
                    (map[n + i] >> 8) as u8,
                    (map[2 * n + i] >> 8) as u8,
                    255,
                ]
            };
            if bits == 8 {
                bytes.iter().flat_map(|&i| colour(u16::from(i))).collect()
            } else {
                unpacked(&bytes, width, bits).flat_map(colour).collect()
            }
        }
        C::GrayA(8) | C::GrayA(16) => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        C::RGB(8) | C::RGB(16) => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        C::RGBA(8) | C::RGBA(16) => bytes,
        // Uncalibrated: what a screen can make of ink.
        C::CMYK(8) | C::CMYK(16) => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let k = 255 - p[3] as u16;
                let ch = |c: u8| ((255 - c as u16) * k / 255) as u8;
                [ch(p[0]), ch(p[1]), ch(p[2]), 255]
            })
            .collect(),
        _ => return None,
    };
    Some(out)
}

/// A folder of a plugin's SVG pages: how many, and the first one's shape.
/// The pages are `1.svg`, `2.svg`, … and stop at the first one missing.
pub fn svg_info(dir: &Path) -> Option<DocInfo> {
    let first = svg_tree(&svg_page_path(dir, 1), false)?;
    let mut pages = 1u32;
    while pages < 10_000 && svg_page_path(dir, pages + 1).is_file() {
        pages += 1;
    }
    let size = first.size();
    Some(DocInfo {
        pages,
        aspect: (size.height() / size.width().max(1.0)).clamp(0.25, 4.0),
    })
}

/// Where page `page` of a plugin's SVG pages is.
pub fn svg_page_path(dir: &Path, page: u32) -> PathBuf {
    dir.join(format!("{page}.svg"))
}

/// Page `page` of a plugin's SVG pages, `width_px` across.
pub fn svg_page(dir: &Path, page: u32, width_px: u32) -> Option<PageImage> {
    let tree = svg_tree(&svg_page_path(dir, page), true)?;
    let w = tree.size().width().max(1.0);
    draw_svg(&tree, width_px.clamp(16, WIDEST) as f32 / w)
}

/// An SVG file drawn so its longer side is `side`: the window's picture of
/// one, as `doc` draws a page.
pub fn svg_fitting(path: &Path, side: u32) -> Option<PageImage> {
    let tree = svg_tree(path, true)?;
    let size = tree.size();
    draw_svg(
        &tree,
        side as f32 / size.width().max(size.height()).max(1.0),
    )
}

/// SVG this program wrote — a metafile's (`picture`) — drawn so its longer
/// side is `side`, with the system's fonts for its text.
pub fn svg_data_fitting(svg: &[u8], side: u32) -> Option<PageImage> {
    let options = resvg::usvg::Options {
        fontdb: FONTS.clone(),
        font_resolver: resvg::usvg::FontResolver {
            select_fallback: fallback(),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(svg, &options).ok()?;
    let size = tree.size();
    draw_svg(
        &tree,
        side as f32 / size.width().max(size.height()).max(1.0),
    )
}

/// Which face draws a character the chosen one lacks. Finding out reads
/// every face on the system — a second for a line of Japanese where no face
/// has it — so each answer is kept, and where no face drew one ideograph,
/// none is looked for the rest.
fn fallback() -> resvg::usvg::FallbackSelectionFn<'static> {
    use resvg::usvg::fontdb::ID;
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    static FOUND: LazyLock<Mutex<HashMap<u32, Option<ID>>>> = LazyLock::new(Default::default);
    let find = resvg::usvg::FontResolver::default_fallback_selector();
    Box::new(move |c, used, db| {
        let code = c as u32;
        // A face may lack one character and have the next; but a system
        // with no face for one ideograph, or kana, or Hangul, has none for
        // any.
        let none = match code {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => 0x11_0001,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F => 0x11_0002,
            0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x2_0000..=0x3_FFFF => 0x11_0003,
            _ => code,
        };
        if let Ok(found) = FOUND.lock() {
            if let Some(None) = found.get(&none) {
                return None;
            }
            if let Some(&Some(id)) = found.get(&code)
                && !used.contains(&id)
            {
                return Some(id);
            }
        }
        let face = broad(c, used, db).or_else(|| find(c, used, db));
        if let Ok(mut found) = FOUND.lock() {
            found.insert(if face.is_some() { code } else { none }, face);
        }
        face
    })
}

/// A face of many scripts, in the weight and style of the one that lacks
/// `c`, before the first face on the disk that has it: resvg shapes the
/// whole line again in the face found and keeps it only if every glyph is
/// there, so a parenthesis in a line of Arabic, found in a face of Latin
/// alone, is a box.
fn broad(
    c: char,
    used: &[resvg::usvg::fontdb::ID],
    db: &resvg::usvg::fontdb::Database,
) -> Option<resvg::usvg::fontdb::ID> {
    use resvg::usvg::fontdb::{Family, Query};
    let base = db.face(*used.first()?)?;
    ["DejaVu Sans", "Noto Sans"].into_iter().find_map(|family| {
        let id = db.query(&Query {
            families: &[Family::Name(family)],
            weight: base.weight,
            stretch: base.stretch,
            style: base.style,
        })?;
        let has = db.with_face_data(id, |data, index| {
            ttf_parser::Face::parse(data, index).is_ok_and(|f| f.glyph_index(c).is_some())
        });
        (!used.contains(&id) && has == Some(true)).then_some(id)
    })
}

/// The system's fonts, loaded once, by the first SVG that writes text.
static FONTS: std::sync::LazyLock<std::sync::Arc<resvg::usvg::fontdb::Database>> =
    std::sync::LazyLock::new(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        std::sync::Arc::new(db)
    });

fn svg_tree(path: &Path, fonts: bool) -> Option<resvg::usvg::Tree> {
    use resvg::usvg;
    let file = crate::open_file(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > SVG_CAP {
        return None;
    }
    let mut raw = Vec::with_capacity(meta.len() as usize);
    file.take(SVG_CAP + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > SVG_CAP {
        return None;
    }
    let unpacked;
    let bytes: &[u8] = if raw.starts_with(&[0x1f, 0x8b]) {
        unpacked = scour_extract::gunzip(&raw, SVG_CAP).ok()?;
        &unpacked
    } else {
        &raw
    };
    let mut options = usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..Default::default()
    };
    // The system's fonts are loaded once, and only for an SVG that writes text.
    if fonts && bytes.windows(5).any(|w| w == b"<text") {
        options.fontdb = FONTS.clone();
    }
    usvg::Tree::from_data(bytes, &options).ok()
}

fn draw_svg(tree: &resvg::usvg::Tree, scale: f32) -> Option<PageImage> {
    use resvg::tiny_skia;
    let size = tree.size();
    let w = (size.width() * scale).round().clamp(1.0, WIDEST as f32) as u32;
    let h = (size.height() * scale)
        .round()
        .clamp(1.0, (WIDEST * 4) as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia keeps its pixels premultiplied; demultiply in place without a second buffer.
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let a16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }
    Some(PageImage {
        width: w,
        height: h,
        rgba,
    })
}

fn scaled(img: image::RgbaImage, width_px: u32) -> PageImage {
    let width = width_px.clamp(16, WIDEST);
    let img = if img.width() > width {
        let h = ((img.height() as u64 * width as u64) / img.width().max(1) as u64).max(1) as u32;
        image::imageops::resize(&img, width, h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    PageImage {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

fn aspect_of(w: u32, h: u32) -> f32 {
    (h as f32 / w.max(1) as f32).clamp(0.25, 4.0)
}

/// A page as a PNG, for a face that shows pictures by URL.
pub fn png(page: &PageImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, page.width, page.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().ok()?;
    w.write_image_data(&page.rgba).ok()?;
    w.finish().ok()?;
    Some(out)
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
