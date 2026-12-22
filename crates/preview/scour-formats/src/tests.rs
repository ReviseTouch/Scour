use super::*;
use std::collections::BTreeSet;

fn set(exts: &[&str]) -> BTreeSet<String> {
    exts.iter().map(|e| (*e).to_owned()).collect()
}

fn rows(keep: impl Fn(&Format) -> bool) -> BTreeSet<String> {
    FORMATS
        .iter()
        .filter(|f| keep(f))
        .map(|f| f.ext.to_owned())
        .collect()
}

#[test]
fn the_table_is_sorted_and_holds_each_extension_once() {
    for pair in FORMATS.windows(2) {
        assert!(
            pair[0].ext < pair[1].ext,
            "{} before {}",
            pair[0].ext,
            pair[1].ext
        );
    }
    for f in FORMATS {
        assert_eq!(f.ext, f.ext.to_ascii_lowercase(), "{} is lowercase", f.ext);
        assert!(!f.ext.contains('.') && f.ext.len() <= 12, "{}", f.ext);
        // A face is told what it draws; a thumbnailer is looked up by type.
        if f.drawn() || f.thumb {
            assert!(f.mime.is_some(), "{} needs its type", f.ext);
        }
    }
}

#[test]
fn an_extension_is_found_in_any_case_and_nothing_else_is() {
    assert_eq!(of("PDF").map(|f| f.ext), Some("pdf"));
    assert_eq!(of_bytes(b"DocX").map(|f| f.ext), Some("docx"));
    assert_eq!(
        of_path(std::path::Path::new("/a/B.JPEG")).map(|f| f.ext),
        Some("jpeg")
    );
    assert!(of("").is_none() && of("txt").is_none() && of("pdfx").is_none());
    assert!(of("averyverylongextension").is_none());
    for f in FORMATS {
        assert_eq!(of(f.ext), Some(f));
    }
}

// **The lists the table replaced, as they stood (2026-11-28), each against the
// question now asked of it** — and what was added to them since, named where
// it was. A change here is a change in what Scour does with a file, and
// should read as one in the diff.

/// Added 2026-11-28: the macro-enabled documents and the templates of
/// Microsoft's formats (office_oxide reads them as their documents),
/// OpenDocument's templates and its flat XML. Not the legacy templates:
/// `.dot` is Graphviz's as often, `.pot` gettext's.
const VARIANTS: &[&str] = &[
    "docm", "dotm", "dotx", "xlsm", "xltm", "xltx", "pptm", "potm", "potx", "ppsm", "ppsx", "ott",
    "ots", "otp", "fodt", "fods", "fodp", "sxw", "stw", "sxc", "stc", "sxi", "sti", "pps", "xlt",
    "xlsb",
];
/// The variants that are zips read here, as their documents are.
const ZIPPED: &[&str] = &[
    "docm", "dotm", "dotx", "xlsm", "xltm", "xltx", "pptm", "potm", "potx", "ppsm", "ppsx", "ott",
    "ots", "otp", "sxw", "stw", "sxc", "stc", "sxi", "sti",
];

/// Since 2026-12-06, the pictures `scour_preview::picture` draws, in both
/// faces: the `image` crate's other decoders, JPEG 2000, a camera's raw
/// file's picture, icons and cursors, X11's, and the picture a program keeps
/// of its document.
#[rustfmt::skip]
const DRAWN: &[&str] = &[
    // Since 2026-12-22, a CAD program's drawing, from above.
    "dxf",
    // And GIMP's picture, a hospital's, and three of older machines.
    "xcf", "dcm", "dicom", "pcx", "sgi", "rgba", "bw", "ras", "sun",
    // The picture kept in a compound file.
    "vsd", "vst", "vss", "pub", "max", "sldprt", "sldasm", "slddrw", "ipt", "iam", "idw", "ipn",
    "tga", "tpic", "qoi", "dds", "hdr", "rgbe", "xyze", "exr",
    "pbm", "pgm", "ppm", "pnm", "pam", "ff", "rle", "geotiff",
    "jp2", "j2k", "j2c", "jpc", "jpf", "jpx", "jxl",
    "avif", "heic", "heics", "heif", "heifs", "hif", "svgz", "cbz",
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "k25", "kdc", "mef", "mos",
    "mrw", "nef", "nrw", "orf", "pef", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
    "cur", "ani", "dib", "icns", "xbm", "xpm",
    "kra", "ora", "sketch", "pages", "numbers", "key", "kth", "template", "nmbtemplate",
    "xmind", "cdr", "procreate", "odg", "otg", "odc", "odf", "odi", "oti", "sxd", "std",
    "fcstd", "vsdx", "vsdm", "vstx", "vstm",
    "blend", "blend1", "eps", "epsf", "epsi", "indd", "indt", "afdesign", "afphoto", "afpub", "af",
    "dwg", "dwt",
];

/// Since 2026-12-06, the 3D models `scour-mesh` reads, drawn and measured
/// as a flow; those of them that are text are drawn only when they are.
const MODELS: &[&str] = &["3ds", "3mf", "glb", "gltf", "obj", "off", "ply", "stl"];
const MODELS_TEXT: &[&str] = &["gltf", "off"];

/// Since 2026-12-06, the structured files drawn as a flow: property lists,
/// certificates, shortcuts, torrents, MIDI, maps, calendars and contacts,
/// Kindle books, NumPy arrays, mailboxes and disk images.
#[rustfmt::skip]
const STRUCTURED: &[&str] = &[
    "plist", "webloc",
    "crt", "cer", "crl", "csr", "der", "p12", "p7b", "p7c", "p7s", "pem", "pfx",
    "lnk", "torrent", "mid", "midi", "kar", "rmi",
    "gpx", "tcx", "kml", "kmz", "geojson", "shp", "ics", "ical", "vcf", "vcard",
    "mobi", "azw", "azw3", "prc", "npy", "npz", "mbox",
    "img", "qcow", "qcow2", "vdi", "vhd", "vhdx", "vmdk",
];
/// Of `STRUCTURED`, those whose bytes hold no words to search.
#[rustfmt::skip]
const STRUCTURED_BINARY: &[&str] = &[
    "der", "p12", "pfx", "lnk", "mid", "midi", "kar", "rmi", "shp", "mobi", "azw", "azw3", "prc",
    "npy", "npz", "img", "qcow", "qcow2", "vdi", "vhd", "vhdx", "vmdk",
];

/// Since 2026-12-06, the archives listed from their own headers — a package's
/// facts beside its files — and the packages that are zips.
#[rustfmt::skip]
const ARCHIVES: &[&str] = &[
    "deb", "udeb", "rpm", "cab", "msu", "iso", "txz", "tzst", "tlz", "taz", "tbz", "tbz2", "cb7", "cbr",
];
#[rustfmt::skip]
const APP_ZIPS: &[&str] = &[
    "aab", "aar", "apk", "apks", "appx", "appxbundle", "crx", "ear", "egg", "ipa", "love",
    "mcaddon", "mcpack", "mcworld", "msix", "msixbundle", "nupkg", "oxt", "pk3", "pk4", "vsix",
    "war", "xapk", "xpi",
];

/// Since 2026-12-06, sound and film under every name the window plays by the
/// system's player: no words in their bytes. Those a desktop draws a frame of
/// are `FILM_THUMBS`; those a browser plays, the drawn list's last six.
#[rustfmt::skip]
const MEDIA: &[&str] = &[
    "3ga", "aif", "aifc", "aiff", "amr", "ape", "au", "awb", "ac3", "caf", "dff", "dsf", "mka",
    "mp2", "mpa", "mpc", "ra", "spx", "tta", "voc", "w64", "wma", "wv", "weba", "m4b", "m4r",
    "f4v", "qt", "mk3d", "mpeg", "mpg",
];
#[rustfmt::skip]
const FILM_THUMBS: &[(&str, &str)] = &[
    ("3gp", "video/3gpp"), ("3g2", "video/3gpp2"), ("asf", "video/x-ms-asf"),
    ("divx", "video/x-msvideo"), ("dv", "video/dv"), ("flv", "video/x-flv"),
    ("m1v", "video/mpeg"), ("m2t", "video/mp2t"), ("m2ts", "video/mp2t"), ("m2v", "video/mpeg"),
    ("mpe", "video/mpeg"), ("mxf", "application/mxf"), ("nut", "video/x-nut"),
    ("ogm", "video/x-ogm+ogg"), ("rm", "application/vnd.rn-realmedia"),
    ("rmvb", "application/vnd.rn-realmedia-vbr"), ("vob", "video/mpeg"),
    ("wmv", "video/x-ms-wmv"), ("wtv", "video/x-ms-wtv"),
    ("f4v", "video/mp4"), ("qt", "video/quicktime"), ("mk3d", "video/x-matroska"),
];

/// Since 2026-12-06, pictures drawn of lines and pages: Illustrator's, as the
/// PDF it is or the preview it keeps; Windows' metafiles, played as SVG.
const VECTOR: &[&str] = &["ai", "ait", "emf", "emz", "wmf", "wmz"];
/// Of `VECTOR`, those whose bytes hold no words to search.
const VECTOR_BINARY: &[&str] = &["emf", "emz", "wmf", "wmz"];

/// Since 2026-12-06, fixed pages: XPS's, written as SVG; zips a content
/// search opens.
const FIXED_PAGES: &[&str] = &["oxps", "xps"];
/// Since 2026-12-06, DjVu's scanned pages: no words in their bytes, the
/// hidden text compressed.
const DJVU: &[&str] = &["djv", "djvu"];
/// Since 2026-12-06, compiled help: its topics flow; its words compressed.
const HELP: &[&str] = &["chm"];
/// Since 2026-12-22, a letter between Turkish offices: a zip of the letter,
/// what is said of it and its attachments.
const LETTERS: &[&str] = &["eyp"];

/// Of `DRAWN`, those that are text: read for their words like any.
const DRAWN_TEXT: &[&str] = &[
    "dxf", "pub", "xbm", "xpm", "eps", "epsf", "epsi", "hdr", "dds", "ff", "rle", "key", "std",
    "template",
];

fn drawn_binary() -> Vec<&'static str> {
    DRAWN
        .iter()
        .copied()
        .filter(|e| !DRAWN_TEXT.contains(e))
        .collect()
}

fn with(old: &[&str], added: &[&str]) -> BTreeSet<String> {
    set(old).union(&set(added)).cloned().collect()
}

#[test]
fn a_variant_is_read_by_a_row_that_reads_itself() {
    for f in FORMATS {
        let like = of(f.like).unwrap_or_else(|| panic!("{} is like {}, not a row", f.ext, f.like));
        assert_eq!(
            like.like, like.ext,
            "{} → {} → {}",
            f.ext, f.like, like.like
        );
        assert_eq!(
            (f.flows, f.converts),
            (like.flows, like.converts),
            "{}",
            f.ext
        );
    }
    for ext in VARIANTS {
        assert!(of(ext).is_some(), "{ext}");
    }
}

#[test]
fn the_preview_draws_what_it_drew() {
    // scour-preview `shape::DRAWN`.
    let whole = [
        ("png", "image/png"),
        ("apng", "image/apng"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("jfif", "image/jpeg"),
        ("jfi", "image/jpeg"),
        ("jif", "image/jpeg"),
        ("jpe", "image/jpeg"),
        ("mpo", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("avif", "image/avif"),
        ("bmp", "image/bmp"),
        ("ico", "image/x-icon"),
        ("svg", "image/svg+xml"),
    ];
    let streamed = [
        ("pdf", "application/pdf"),
        ("mp3", "audio/mpeg"),
        ("m4a", "audio/mp4"),
        ("aac", "audio/aac"),
        ("oga", "audio/ogg"),
        ("ogg", "audio/ogg"),
        ("opus", "audio/ogg"),
        ("wav", "audio/wav"),
        ("flac", "audio/flac"),
        ("mp4", "video/mp4"),
        ("m4v", "video/mp4"),
        ("webm", "video/webm"),
        ("ogv", "video/ogg"),
        ("mov", "video/quicktime"),
        ("mkv", "video/x-matroska"),
        // Added 2026-12-06: the same containers under other names.
        ("weba", "audio/webm"),
        ("m4b", "audio/mp4"),
        ("m4r", "audio/mp4"),
        ("f4v", "video/mp4"),
        ("qt", "video/quicktime"),
        ("mk3d", "video/x-matroska"),
    ];
    for (ext, mime) in whole {
        let f = of(ext).unwrap();
        assert_eq!((f.shown, f.mime), (Shown::Whole, Some(mime)), "{ext}");
    }
    for (ext, mime) in streamed {
        let f = of(ext).unwrap();
        assert_eq!((f.shown, f.mime), (Shown::Streamed, Some(mime)), "{ext}");
    }
    let drawn: Vec<&str> = whole.iter().chain(&streamed).map(|(e, _)| *e).collect();
    assert_eq!(rows(Format::drawn), set(&drawn));
}

#[test]
fn the_same_documents_are_made_into_pages_and_flow() {
    // scour-preview `office::OFFICE_EXTS`.
    assert_eq!(
        rows(|f| f.converts),
        with(
            &[
                "doc", "docx", "odt", "rtf", "ppt", "pptx", "odp", "xls", "xlsx", "ods"
            ],
            VARIANTS
        )
    );
    // scour-flow `flows`.
    assert_eq!(
        rows(|f| f.flows),
        with(
            &[
                "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp"
            ],
            &[
                VARIANTS,
                &[
                    "md", "markdown", "csv", "tsv", "html", "htm", "xhtml", "epub", "eml", "mht",
                    "mhtml",
                ],
                &["zip", "jar", "whl", "tar", "tgz", "gz", "cbt"],
                &[
                    "ipynb",
                    "msg",
                    "rtf",
                    "rar",
                    "7z",
                    "db",
                    "db3",
                    "dbf",
                    "sqlite",
                    "sqlite3",
                    "mdb",
                    "accdb",
                    "emlx",
                    "oft",
                    "mobileconfig",
                ],
                &["ttf", "otf", "ttc", "otc"],
                &["rst", "adoc", "asciidoc", "org"],
                &[
                    "1", "1p", "2", "3", "3p", "3pm", "4", "5", "6", "7", "8", "9", "man", "mdoc"
                ],
                &["pod", "texi", "texinfo", "txi", "typ"],
                &["dbk", "docbook", "fb2", "nxml", "opml"],
                &["tex", "latex", "ltx", "bib"],
                MODELS,
                STRUCTURED,
                ARCHIVES,
                APP_ZIPS,
                HELP,
                LETTERS,
            ]
            .concat()
        )
    );
}

#[test]
fn words_are_read_where_they_were() {
    // scour-extract `document::kind_of`.
    assert_eq!(
        rows(|f| f.read == Read::Here),
        with(
            &["docx", "odt", "ods", "odp", "pptx", "xlsx", "udf", "rtf"],
            &[ZIPPED, &["fodt", "fods", "fodp"]].concat()
        )
    );
    // scour-grep `texts::handed_over`.
    assert_eq!(
        rows(Format::handed_over),
        with(
            &[
                "pdf", "doc", "dot", "xls", "xlt", "ppt", "pps", "pot", "eml", "emlx", "oft"
            ],
            &["msg", "mht", "mhtml"]
        )
    );
    // scour-doctext `Format::of`: which of an OLE2 file's three a name says,
    // and a message by its name.
    for (ext, name) in [
        ("doc", "doc"),
        ("dot", "doc"),
        ("xls", "xls"),
        ("xlt", "xls"),
        ("ppt", "ppt"),
        ("pps", "ppt"),
        ("pot", "ppt"),
        ("eml", "eml"),
        ("pdf", "pdf"),
        ("msg", "msg"),
        ("emlx", "eml"),
        ("oft", "msg"),
    ] {
        assert_eq!(of(ext).unwrap().read, Read::Extractor(name), "{ext}");
    }
}

#[test]
fn a_zip_is_opened_and_passed_by_as_it_was() {
    // scour-grep `zip::role`.
    assert_eq!(
        rows(|f| f.zip),
        with(
            &[
                "udf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "zip", "jar", "whl"
            ],
            &[ZIPPED, &["kmz"], APP_ZIPS, FIXED_PAGES, LETTERS].concat()
        )
    );
    assert_eq!(
        rows(|f| f.markup),
        set(&["xhtml", "html", "htm", "opf", "ncx"])
    );
    assert_eq!(
        rows(|f| f.binary),
        with(
            &[
                drawn_binary(),
                MODELS
                    .iter()
                    .copied()
                    .filter(|e| !MODELS_TEXT.contains(e))
                    .collect(),
                STRUCTURED_BINARY.to_vec(),
                ARCHIVES.iter().copied().filter(|e| *e != "iso").collect(),
                MEDIA.to_vec(),
                FILM_THUMBS.iter().map(|(e, _)| *e).collect(),
                VECTOR_BINARY.to_vec(),
                DJVU.to_vec(),
                HELP.to_vec(),
            ]
            .concat(),
            &[
                "png", "apng", "jpg", "jpeg", "jfi", "jif", "jpe", "mpo", "gif", "webp", "avif",
                "bmp", "ico", "tif", "tiff", "mp3", "mp4", "m4a", "mkv", "avi", "mov", "webm",
                "wav", "flac", "ogg", "opus", "woff", "woff2", "ttf", "otf", "otc", "eot", "so",
                "dll", "dylib", "exe", "o", "obj", "a", "lib", "rlib", "rmeta", "pdb", "class",
                "dex", "pyc", "wasm", "7z", "rar", "gz", "bz2", "xz", "zst", "lz4", "iso", "img",
                "dmg", "pdf", "db", "sqlite", "parquet", "dbf", "accdb", "edb", "fdb", "ibd",
                "ldb", "mdb", "mdf", "myd", "myi", "ndf", "nsf", "realm", "sdf", "xlsb",
            ]
        ),
    );
    // Each is one of the three at most, so their order did not matter.
    for f in FORMATS {
        assert!(
            u8::from(f.zip) + u8::from(f.markup) + u8::from(f.binary) <= 1,
            "{}",
            f.ext
        );
    }
}

#[test]
fn databases_are_named_once_here() {
    // scour-grep `database::named`; SQLite's and dBase's are read by their rows.
    assert_eq!(
        rows(|f| f.database),
        set(&[
            "db", "db3", "sqlite", "sqlite3", "dbf", "accdb", "edb", "fdb", "ibd", "ldb", "mdb",
            "mdf", "myd", "myi", "ndf", "nsf", "realm", "sdf",
        ])
    );
}

#[test]
fn thumbnails_and_the_windows_own_pictures_are_the_same() {
    // scour-thumbs `known::fill_unix_fallbacks::CORE_EXTS`.
    let core = [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("jfif", "image/jpeg"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
        ("bmp", "image/bmp"),
        ("tif", "image/tiff"),
        ("tiff", "image/tiff"),
        ("avif", "image/avif"),
        ("heic", "image/heic"),
        ("heif", "image/heif"),
        ("jxl", "image/jxl"),
        ("svg", "image/svg+xml"),
        ("pdf", "application/pdf"),
        ("mp4", "video/mp4"),
        ("m4v", "video/mp4"),
        ("mkv", "video/x-matroska"),
        ("webm", "video/webm"),
        ("mov", "video/quicktime"),
        ("avi", "video/x-msvideo"),
        ("mpeg", "video/mpeg"),
        ("mpg", "video/mpeg"),
    ];
    for (ext, mime) in core {
        assert_eq!(of(ext).unwrap().mime, Some(mime), "{ext}");
    }
    for (ext, mime) in FILM_THUMBS {
        assert_eq!(of(ext).unwrap().mime, Some(*mime), "{ext}");
    }
    let exts: Vec<&str> = core.iter().chain(FILM_THUMBS).map(|(e, _)| *e).collect();
    assert_eq!(rows(|f| f.thumb), set(&exts));
    // `scour_show::picture::is_direct`; and since 2026-11-28 the
    // pictures `image` decodes with its features turned on there, and
    // Photoshop's, which `scour-psd` reads; and since 2026-11-30 SVG, which
    // resvg draws; and since 2026-12-06 `DRAWN`.
    assert_eq!(
        rows(|f| f.direct),
        with(
            &[
                "png", "apng", "jpg", "jpeg", "jfif", "jfi", "jif", "jpe", "mpo"
            ],
            &[
                "gif", "webp", "bmp", "ico", "tif", "tiff", "psd", "psb", "svg"
            ]
        )
        .union(&set(DRAWN))
        .cloned()
        .collect::<BTreeSet<String>>()
        .union(&set(VECTOR))
        .cloned()
        .collect()
    );
}

#[test]
fn the_printed_table_has_a_line_for_every_row() {
    let table = table();
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), FORMATS.len() + 1);
    assert!(lines[0].starts_with("ext"));
    for (line, f) in lines[1..].iter().zip(FORMATS) {
        assert_eq!(line.split_whitespace().next(), Some(f.ext));
    }
    assert!(table.contains("extractor:pdf") && table.contains("application/pdf"));
}

#[test]
fn a_tar_packed_whole_is_known_by_its_name() {
    use std::path::Path;
    let tar = |p: &str| packed_tar(Path::new(p)).map(|f| f.ext);
    assert_eq!(
        tar("/var/cache/pacman/pkg/zstd-1.5.7-2-x86_64.pkg.tar.zst"),
        Some("tar")
    );
    assert_eq!(tar("linux-6.12.tar.XZ"), Some("tar"));
    assert_eq!(tar("a.tar.bz2"), Some("tar"));
    assert_eq!(tar("a.tar.lz"), Some("tar"));
    // A module packed alone is no archive; nor is a name that is all suffix.
    assert_eq!(tar("/usr/lib/modules/6.12/kernel/ext4.ko.zst"), None);
    assert_eq!(tar("firmware.bin.xz"), None);
    assert_eq!(tar(".tar.zst"), None);
    assert_eq!(tar("a.tar.gz"), None, "its own row lists it");
}

#[test]
fn a_name_in_any_script_is_looked_at_whole() {
    use std::path::Path;
    // Every length of name against every width of letter: a name cut by its
    // bytes is cut inside one of them.
    for letter in ["a", "ş", "な", "😀"] {
        for n in 1..8 {
            for end in ["parquet", "zst", "tar.zst", "gz", "tar.gz", "な", "1.GZ"] {
                let name = format!("{}.{end}", letter.repeat(n));
                let at = Path::new(&name);
                let row = |f: Option<&'static Format>| f.map(|f| f.ext);
                assert_eq!(
                    row(packed_tar(at)),
                    (end == "tar.zst").then_some("tar"),
                    "{name}"
                );
                assert_eq!(row(gzipped(at)), (end == "1.GZ").then_some("1"), "{name}");
                let _ = of_path(at);
            }
        }
    }
}

#[test]
fn a_file_gzipped_whole_is_what_is_inside() {
    use std::path::Path;
    let inside = |p: &str| gzipped(Path::new(p)).map(|f| f.ext);
    assert_eq!(inside("/usr/share/man/man1/ls.1.gz"), Some("1"));
    assert_eq!(inside("perlfunc.3pm.GZ"), Some("3pm"));
    assert_eq!(inside("data.csv.gz"), Some("csv"));
    // An archive inside is listed; a name with nothing inside it is no row.
    assert_eq!(inside("src.tar.gz"), None);
    assert_eq!(inside("notes.gz"), None);
    assert_eq!(inside("log.txt.gz"), None);
    assert!(of("1").is_some_and(|f| f.text_only && f.like == "man"));
}
