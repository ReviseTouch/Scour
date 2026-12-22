//! Extension, filename, and magic-byte resolution with mismatch detection.

use crate::catalog::{self, Catalog, RawFormat};
use crate::types::{Container, FileTypeInfo};

const GENERIC_EXTS: &[&str] = &[
    "bin", "dat", "raw", "tmp", "bak", "old", "img", "pak", "out",
];

/// `(formats, extensions, magic_rules)` present in the embedded catalog.
pub fn catalog_counts() -> (usize, usize, usize) {
    catalog::get().counts()
}

/// Look up format metadata by extension alone (case-insensitive, with or without leading `.`).
pub fn by_ext(ext: &str, lang: &str) -> Option<FileTypeInfo> {
    let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if clean.is_empty() {
        return None;
    }
    let cat = catalog::get();
    let idx = cat.find_ext(&clean)?;
    Some(materialize(cat, idx, &clean, is_turkish(lang)))
}

/// Identify a file format strictly from its leading bytes (`head`, ideally 64–256 bytes).
pub fn by_magic(head: &[u8], lang: &str) -> Option<FileTypeInfo> {
    let cat = catalog::get();
    let idx = cat.find_magic(head)?;
    let turkish = is_turkish(lang);
    let mut info = materialize(cat, idx, cat.str_at(cat.formats[idx].ext), turkish);
    info.magic_name = info.name.clone();
    Some(info)
}

/// Identify a file from its filename/path and optional leading header bytes,
/// disambiguating generic extensions and flagging header-vs-extension mismatches.
pub fn identify(file_name: &str, head: Option<&[u8]>, lang: &str) -> Option<FileTypeInfo> {
    let turkish = is_turkish(lang);
    let cat = catalog::get();
    let leaf = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .trim();
    let lower = leaf.to_ascii_lowercase();

    let (name_idx, matched_ext) = resolve_name_or_ext(cat, &lower);
    let magic_idx = head
        .filter(|b| b.len() >= 2)
        .and_then(|b| cat.find_magic(b));

    match (name_idx, magic_idx) {
        (None, None) => None,
        (None, Some(midx)) => {
            let mut info = materialize(cat, midx, &matched_ext, turkish);
            info.magic_name = info.name.clone();
            Some(info)
        }
        (Some(nidx), None) => Some(materialize(cat, nidx, &matched_ext, turkish)),
        (Some(nidx), Some(midx)) => {
            if nidx == midx {
                let mut info = materialize(cat, nidx, &matched_ext, turkish);
                info.magic_name = info.name.clone();
                return Some(info);
            }
            // Generic extensions (.bin, .img, .dat) or ambiguous .ts starting with MPEG-TS 0x47:
            // promote the concrete magic match instead of flagging a mismatch.
            let m_mime = cat.str_at(cat.formats[midx].mime);
            let promote_magic = GENERIC_EXTS.contains(&matched_ext.as_str())
                || (matched_ext == "ts" && m_mime == "video/mp2t");
            if promote_magic {
                let mut info = materialize(cat, midx, &matched_ext, turkish);
                info.magic_name = info.name.clone();
                return Some(info);
            }
            let magic_info = materialize(cat, midx, "", turkish);
            let compatible = are_compatible(cat, &cat.formats[nidx], &cat.formats[midx]);
            let mut info = materialize(cat, nidx, &matched_ext, turkish);
            info.magic_name = magic_info.name;
            info.magic_mismatch = !compatible;
            Some(info)
        }
    }
}

fn resolve_name_or_ext(cat: &Catalog, lower_leaf: &str) -> (Option<usize>, String) {
    if lower_leaf.is_empty() {
        return (None, String::new());
    }
    if let Some(idx) = cat.find_name(lower_leaf) {
        let ext = lower_leaf
            .rsplit_once('.')
            .map_or("", |(_, e)| e)
            .to_owned();
        return (Some(idx), ext);
    }
    // Check two-part compound extension first (e.g. `tar.gz`, `tar.zst`, `tar.xz`).
    if let Some((stem, ext2)) = lower_leaf.rsplit_once('.')
        && !ext2.is_empty()
    {
        if let Some((_, ext1)) = stem.rsplit_once('.')
            && !ext1.is_empty()
        {
            let compound = format!("{ext1}.{ext2}");
            if let Some(idx) = cat.find_ext(&compound) {
                return (Some(idx), compound);
            }
        }
        if let Some(idx) = cat.find_ext(ext2) {
            return (Some(idx), ext2.to_owned());
        }
        return (None, ext2.to_owned());
    }
    (None, String::new())
}

fn are_compatible(cat: &Catalog, declared: &RawFormat, magic: &RawFormat) -> bool {
    let d_mime = cat.str_at(declared.mime);
    let m_mime = cat.str_at(magic.mime);
    if !d_mime.is_empty() && d_mime == m_mime {
        return true;
    }
    let m_ext = cat.str_at(magic.ext);
    // Magic detected the underlying container of the declared format (e.g. APK/DOCX/UDF inside ZIP).
    match declared.container {
        Container::Zip
            if magic.container == Container::Zip
                || m_ext == "zip"
                || m_mime == "application/zip" =>
        {
            return true;
        }
        Container::Xml
            if magic.container == Container::Xml || m_ext == "xml" || m_mime.contains("xml") =>
        {
            return true;
        }
        Container::Text if magic.container == Container::Text || m_mime.starts_with("text/") => {
            return true;
        }
        Container::Gzip
            if magic.container == Container::Gzip || m_ext == "gz" || m_mime.contains("gzip") =>
        {
            return true;
        }
        Container::Sqlite if magic.container == Container::Sqlite || m_mime.contains("sqlite") => {
            return true;
        }
        Container::Elf
            if magic.container == Container::Elf
                || m_mime.contains("executable")
                || m_mime.contains("sharedlib") =>
        {
            return true;
        }
        Container::Pe
            if magic.container == Container::Pe
                || m_ext == "exe"
                || m_mime.contains("executable") =>
        {
            return true;
        }
        Container::Riff if magic.container == Container::Riff || m_mime.contains("riff") => {
            return true;
        }
        Container::IsoBmff
            if magic.container == Container::IsoBmff
                || m_mime.starts_with("video/")
                || m_mime.starts_with("audio/")
                || m_mime.starts_with("image/heic")
                || m_mime.starts_with("image/avif") =>
        {
            return true;
        }
        Container::Ole2
            if magic.container == Container::Ole2
                || m_mime.contains("ole")
                || m_mime.contains("msword")
                || m_mime.contains("ms-excel")
                || m_mime.contains("ms-powerpoint") =>
        {
            return true;
        }
        Container::Tar if magic.container == Container::Tar || m_ext == "tar" => return true,
        Container::Pdf if magic.container == Container::Pdf || m_ext == "pdf" => return true,
        _ => {}
    }
    // Same media family for closely related containers (e.g. Matroska/WebM, MP4/MOV/M4A, TIFF/RAW).
    for group in [
        &["mkv", "webm", "mka"][..],
        &["mp4", "m4v", "m4a", "mov", "3gp", "heic", "heif", "avif"],
        &["tif", "tiff", "dng", "cr2", "nef", "arw"],
        &["ogg", "oga", "ogv", "opus", "spx"],
        &["exe", "dll", "sys", "scr", "efi"],
        &["so", "elf", "ko", "oat", "odex"],
    ] {
        let d_ext = cat.str_at(declared.ext);
        if group.contains(&d_ext) && group.contains(&m_ext) {
            return true;
        }
    }
    // Plain-text / script / source formats matching another text/script magic header (e.g. shebang).
    (d_mime.starts_with("text/")
        || d_mime.contains("json")
        || d_mime.contains("xml")
        || d_mime.contains("javascript"))
        && (m_mime.starts_with("text/") || m_mime.contains("script"))
}

fn materialize(cat: &Catalog, idx: usize, ext: &str, turkish: bool) -> FileTypeInfo {
    let f = &cat.formats[idx];
    let name_en = cat.str_at(f.name_en);
    let name_tr = cat.str_at(f.name_tr);
    let desc_en = cat.str_at(f.desc_en);
    let desc_tr = cat.str_at(f.desc_tr);
    let name = if turkish && !name_tr.is_empty() {
        name_tr
    } else if !name_en.is_empty() {
        name_en
    } else {
        name_tr
    };
    let summary = if turkish && !desc_tr.is_empty() {
        desc_tr
    } else {
        desc_en
    };
    let full = cat.str_at(f.full_name);
    let full_name = if !full.is_empty() && !full.eq_ignore_ascii_case(name) {
        full.to_owned()
    } else if turkish
        && !name_tr.is_empty()
        && !name_en.is_empty()
        && !name_tr.eq_ignore_ascii_case(name_en)
    {
        name_en.to_owned()
    } else {
        String::new()
    };
    let chosen_ext = if !ext.is_empty() {
        ext
    } else {
        cat.str_at(f.ext)
    };
    FileTypeInfo {
        ext: chosen_ext.to_owned(),
        name: name.to_owned(),
        full_name,
        summary: summary.to_owned(),
        developer: cat.str_at(f.developer).to_owned(),
        mime: cat.str_at(f.mime).to_owned(),
        container: f.container.label(turkish).to_owned(),
        magic_name: String::new(),
        magic_mismatch: false,
    }
}

fn is_turkish(lang: &str) -> bool {
    lang.trim()
        .get(..2)
        .is_some_and(|p| p.eq_ignore_ascii_case("tr"))
}
