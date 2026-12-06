//! The table. One row per extension, sorted, each extension once — which
//! `the_table_is_sorted_and_holds_each_extension_once` holds it to.

use crate::{Format, Read, Shown};

/// A row that says nothing yet: shown by its bytes, read as text.
const fn f(ext: &'static str) -> Format {
    Format {
        ext,
        like: ext,
        mime: None,
        shown: Shown::Sniffed,
        thumb: false,
        direct: false,
        converts: false,
        flows: false,
        read: Read::Bytes,
        zip: false,
        markup: false,
        binary: false,
        text_only: false,
        database: false,
    }
}

impl Format {
    /// Read by `ext`'s reader.
    const fn like(self, ext: &'static str) -> Format {
        Format { like: ext, ..self }
    }
    /// A picture a face draws whole.
    const fn whole(self, mime: &'static str) -> Format {
        Format {
            mime: Some(mime),
            shown: Shown::Whole,
            ..self
        }
    }
    /// A PDF, audio or video a face streams.
    const fn streamed(self, mime: &'static str) -> Format {
        Format {
            mime: Some(mime),
            shown: Shown::Streamed,
            ..self
        }
    }
    /// A type the desktop's thumbnailers are asked for by.
    const fn thumb(self, mime: &'static str) -> Format {
        Format {
            mime: Some(mime),
            thumb: true,
            ..self
        }
    }
    const fn thumbed(self) -> Format {
        Format {
            thumb: true,
            ..self
        }
    }
    const fn direct(self) -> Format {
        Format {
            direct: true,
            ..self
        }
    }
    const fn converts(self) -> Format {
        Format {
            converts: true,
            ..self
        }
    }
    const fn flows(self) -> Format {
        Format {
            flows: true,
            ..self
        }
    }
    const fn here(self) -> Format {
        Format {
            read: Read::Here,
            ..self
        }
    }
    const fn extractor(self, name: &'static str) -> Format {
        Format {
            read: Read::Extractor(name),
            ..self
        }
    }
    const fn zip(self) -> Format {
        Format { zip: true, ..self }
    }
    const fn markup(self) -> Format {
        Format {
            markup: true,
            ..self
        }
    }
    const fn text_only(self) -> Format {
        Format {
            text_only: true,
            ..self
        }
    }
    const fn database(self) -> Format {
        Format {
            database: true,
            ..self
        }
    }
    const fn binary(self) -> Format {
        Format {
            binary: true,
            ..self
        }
    }
}

/// Every extension Scour does something with beyond reading its bytes.
pub static FORMATS: &[Format] = &[
    // A manual page, roff in `man` or `mdoc`, by its section's number:
    // drawn when its bytes are text and say they are roff.
    f("1").like("man").flows().text_only(),
    f("1p").like("man").flows().text_only(),
    f("2").like("man").flows().text_only(),
    f("3").like("man").flows().text_only(),
    f("3ds").flows().binary(),
    f("3fr").direct().binary(),
    // A 3D model, drawn and measured (`scour-mesh`).
    f("3mf").flows().binary(),
    f("3p").like("man").flows().text_only(),
    f("3pm").like("man").flows().text_only(),
    f("4").like("man").flows().text_only(),
    f("5").like("man").flows().text_only(),
    f("6").like("man").flows().text_only(),
    f("7").like("man").flows().text_only(),
    f("7z").flows().binary(),
    f("8").like("man").flows().text_only(),
    f("9").like("man").flows().text_only(),
    f("a").binary(),
    f("aac").streamed("audio/aac"),
    f("accdb").database().binary(),
    // AsciiDoc, drawn as Asciidoctor lays it out.
    f("adoc").flows(),
    f("af").direct().binary(),
    f("afdesign").direct().binary(),
    f("afphoto").direct().binary(),
    f("afpub").direct().binary(),
    f("ani").direct().binary(),
    f("arw").direct().binary(),
    f("asciidoc").like("adoc").flows(),
    f("avi").thumb("video/x-msvideo").binary(),
    f("avif").whole("image/avif").thumbed().binary(),
    // BibTeX, drawn as its references.
    f("bib").flows(),
    f("blend").direct().binary(),
    f("bmp").whole("image/bmp").thumbed().direct().binary(),
    f("bz2").binary(),
    f("cdr").direct().binary(),
    f("class").binary(),
    f("cr2").direct().binary(),
    f("cr3").direct().binary(),
    f("crw").direct().binary(),
    // Separated values, drawn as a sheet.
    f("csv").flows(),
    f("cur").direct().binary(),
    // A SQLite database, drawn as its tables; a `.db` that is not one is refused.
    f("db").like("sqlite").flows().database().binary(),
    f("db3").like("sqlite").flows().database(),
    // A dBase table, drawn as a sheet and searched by its rows.
    f("dbf").flows().database().binary(),
    // DocBook, drawn by its elements: sections, lists, code, tables, notes.
    f("dbk").like("docbook").flows(),
    f("dcr").direct().binary(),
    f("dds").direct(),
    f("dex").binary(),
    f("dib").direct().binary(),
    f("dll").binary(),
    f("dmg").binary(),
    f("dng").direct().binary(),
    f("doc").converts().flows().extractor("doc"),
    f("docbook").flows(),
    // A macro-enabled document and the templates are a document's container.
    f("docm").like("docx").converts().flows().here().zip(),
    f("docx").converts().flows().here().zip(),
    // Graphviz writes `.dot` too, gettext `.pot`: a legacy template is
    // handed over only when its bytes are OLE2, never drawn by its name.
    f("dot").extractor("doc"),
    f("dotm").like("docx").converts().flows().here().zip(),
    f("dotx").like("docx").converts().flows().here().zip(),
    f("dylib").binary(),
    f("edb").database().binary(),
    // A message, drawn: who to whom, its body as a page, what is attached.
    f("eml").flows().extractor("eml"),
    f("eot").binary(),
    f("eps").direct(),
    f("epsf").direct(),
    f("epsi").direct(),
    // An e-book, drawn chapter by chapter in its reading order.
    f("epub").flows().zip(),
    f("erf").direct().binary(),
    f("exe").binary(),
    f("exr").direct().binary(),
    // FictionBook: its sections, poems, and the pictures it carries.
    f("fb2").flows(),
    f("fdb").database().binary(),
    f("flac").streamed("audio/flac").binary(),
    // OpenDocument as one XML file, no zip: its words between its tags.
    f("fodp").like("fodt").converts().flows().here(),
    f("fods").like("fodt").converts().flows().here(),
    f("fodt").converts().flows().here(),
    f("gif").whole("image/gif").thumbed().direct().binary(),
    f("glb").like("gltf").flows().binary(),
    f("gltf").flows(),
    // An archive, drawn as what it holds; a gzip is read as a tar inside.
    f("gz").like("tar").flows().binary(),
    f("hdr").direct(),
    f("heic").thumb("image/heic"),
    f("heif").thumb("image/heif"),
    // A page, drawn as its words: never its own markup, never its scripts.
    f("htm").like("html").flows().markup(),
    f("html").flows().markup(),
    f("ibd").database().binary(),
    f("icns").direct().binary(),
    f("ico").whole("image/x-icon").direct().binary(),
    f("iiq").direct().binary(),
    f("img").binary(),
    f("indd").direct().binary(),
    f("indt").direct().binary(),
    // A notebook: its cells, and what they printed.
    f("ipynb").flows(),
    f("iso").binary(),
    f("j2c").direct().binary(),
    f("j2k").direct().binary(),
    f("jar").like("zip").flows().zip(),
    f("jfif").whole("image/jpeg").thumbed().direct(),
    f("jp2").direct().binary(),
    f("jpeg").whole("image/jpeg").thumbed().direct().binary(),
    f("jpf").direct().binary(),
    f("jpg").whole("image/jpeg").thumbed().direct().binary(),
    f("jpx").direct().binary(),
    f("jxl").thumb("image/jxl"),
    f("k25").direct().binary(),
    f("kdc").direct().binary(),
    f("kra").direct().binary(),
    f("latex").like("tex").flows(),
    f("ldb").database().binary(),
    f("lib").binary(),
    f("ltx").like("tex").flows(),
    f("lz4").binary(),
    f("m4a").streamed("audio/mp4").binary(),
    f("m4v").streamed("video/mp4").thumbed(),
    f("man").flows().text_only(),
    f("markdown").like("md").flows(),
    // Markdown, drawn as it reads: headings, lists, tables, code.
    f("md").flows(),
    f("mdb").database().binary(),
    f("mdf").database().binary(),
    f("mdoc").like("man").flows().text_only(),
    f("mef").direct().binary(),
    f("mkv").streamed("video/x-matroska").thumbed().binary(),
    f("mos").direct().binary(),
    f("mov").streamed("video/quicktime").thumbed().binary(),
    f("mp3").streamed("audio/mpeg").binary(),
    f("mp4").streamed("video/mp4").thumbed().binary(),
    f("mpeg").thumb("video/mpeg"),
    f("mpg").thumb("video/mpeg"),
    f("mrw").direct().binary(),
    // An Outlook message: drawn as an e-mail is, its words handed over.
    f("msg").flows().extractor("msg"),
    f("myd").database().binary(),
    f("myi").database().binary(),
    f("ncx").markup(),
    f("ndf").database().binary(),
    f("nef").direct().binary(),
    f("nrw").direct().binary(),
    f("nsf").database().binary(),
    f("numbers").direct().binary(),
    // JATS, a journal article, as PubMed Central keeps it.
    f("nxml").flows(),
    f("o").binary(),
    // A compiled object, or a Wavefront model: drawn when its bytes are text.
    f("obj").flows().text_only().binary(),
    f("odg").direct().binary(),
    f("odp").converts().flows().here().zip(),
    f("ods").converts().flows().here().zip(),
    f("odt").converts().flows().here().zip(),
    // A model, or a file switched off by its name: drawn when it says OFF.
    f("off").flows().text_only(),
    f("oga").streamed("audio/ogg"),
    f("ogg").streamed("audio/ogg").binary(),
    f("ogv").streamed("video/ogg"),
    f("opf").markup(),
    // An outline, its items nested, each with its note.
    f("opml").flows(),
    f("opus").streamed("audio/ogg").binary(),
    f("ora").direct().binary(),
    f("orf").direct().binary(),
    // A font, drawn as its letters.
    // Org, drawn as Org mode lays it out: headlines, lists, tables, blocks.
    f("org").flows(),
    f("otf").like("ttf").flows().binary(),
    f("otg").direct().binary(),
    // OpenDocument's templates: its documents' containers.
    f("otp").like("odp").converts().flows().here().zip(),
    f("ots").like("ods").converts().flows().here().zip(),
    f("ott").like("odt").converts().flows().here().zip(),
    f("pages").direct().binary(),
    f("pam").direct().binary(),
    f("parquet").binary(),
    f("pbm").direct().binary(),
    f("pdb").binary(),
    f("pdf")
        .streamed("application/pdf")
        .thumbed()
        .extractor("pdf")
        .binary(),
    f("pef").direct().binary(),
    f("pgm").direct().binary(),
    f("ply").flows().binary(),
    f("png").whole("image/png").thumbed().direct().binary(),
    f("pnm").direct().binary(),
    // Perl's documentation, drawn as perlpod lays it out.
    f("pod").flows(),
    f("pot").extractor("ppt"),
    f("potm").like("pptx").converts().flows().here().zip(),
    f("potx").like("pptx").converts().flows().here().zip(),
    f("ppm").direct().binary(),
    f("pps").extractor("ppt"),
    f("ppsm").like("pptx").converts().flows().here().zip(),
    f("ppsx").like("pptx").converts().flows().here().zip(),
    f("ppt").converts().flows().extractor("ppt"),
    f("pptm").like("pptx").converts().flows().here().zip(),
    f("pptx").converts().flows().here().zip(),
    f("procreate").direct().binary(),
    // Photoshop's: the flattened picture every file keeps beside its layers,
    // read by the window itself (`scour-psd`). No browser draws one. Not
    // marked binary: inside a zip a content search reads it as it did.
    f("psb").direct(),
    f("psd").direct(),
    f("pyc").binary(),
    f("qoi").direct().binary(),
    f("raf").direct().binary(),
    f("rar").flows().binary(),
    f("realm").database().binary(),
    f("rlib").binary(),
    f("rmeta").binary(),
    // reStructuredText, drawn as it reads: titles, lists, tables, directives.
    f("rst").flows(),
    f("rtf").converts().flows().here(),
    f("rw2").direct().binary(),
    f("rwl").direct().binary(),
    f("sdf").database().binary(),
    f("sketch").direct().binary(),
    f("so").binary(),
    f("sqlite").flows().database().binary(),
    f("sqlite3").like("sqlite").flows().database(),
    f("sr2").direct().binary(),
    f("srf").direct().binary(),
    f("srw").direct().binary(),
    f("stl").flows().binary(),
    // Drawn by the window itself (resvg), sharp at any size: Windows has no
    // thumbnailer for it, and a desktop's `rsvg-convert` may not be there.
    f("svg").whole("image/svg+xml").thumbed().direct(),
    f("tar").flows(),
    // LaTeX, read, not typeset: its sections, words, lists, tables, math as written.
    f("tex").flows(),
    // A Texinfo manual, drawn as makeinfo lays it out for a reader.
    f("texi").like("texinfo").flows(),
    f("texinfo").flows(),
    f("tga").direct().binary(),
    f("tgz").like("tar").flows(),
    f("tif").thumb("image/tiff").direct().binary(),
    f("tiff").thumb("image/tiff").direct().binary(),
    f("tsv").like("csv").flows(),
    f("ttc").like("ttf").flows(),
    f("ttf").flows().binary(),
    f("txi").like("texinfo").flows(),
    // Typst, its markup and elements drawn; its code is not run.
    f("typ").flows(),
    f("udf").here().zip(),
    f("wasm").binary(),
    f("wav").streamed("audio/wav").binary(),
    f("webm").streamed("video/webm").thumbed().binary(),
    f("webp").whole("image/webp").thumbed().direct().binary(),
    f("whl").like("zip").flows().zip(),
    f("woff").binary(),
    f("woff2").binary(),
    f("x3f").direct().binary(),
    f("xbm").direct(),
    f("xhtml").like("html").flows().markup(),
    f("xls").converts().flows().extractor("xls"),
    f("xlsm").like("xlsx").converts().flows().here().zip(),
    f("xlsx").converts().flows().here().zip(),
    f("xlt").extractor("xls"),
    f("xltm").like("xlsx").converts().flows().here().zip(),
    f("xltx").like("xlsx").converts().flows().here().zip(),
    f("xmind").direct().binary(),
    f("xpm").direct(),
    f("xz").binary(),
    f("zip").flows().zip(),
    f("zst").binary(),
];
