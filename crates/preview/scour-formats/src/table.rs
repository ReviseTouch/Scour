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
    f("3g2").thumb("video/3gpp2").binary(),
    f("3ga").binary(),
    f("3gp").thumb("video/3gpp").binary(),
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
    // An application's or a library's package, a zip: listed as one, and
    // opened as one when it sits inside another.
    f("aab").like("zip").flows().zip(),
    f("aac").streamed("audio/aac"),
    f("aar").like("zip").flows().zip(),
    f("ac3").binary(),
    f("accdb").like("mdb").flows().database().binary(),
    // AsciiDoc, drawn as Asciidoctor lays it out.
    f("adoc").flows(),
    f("af").direct().binary(),
    f("afdesign").direct().binary(),
    f("afphoto").direct().binary(),
    f("afpub").direct().binary(),
    // Illustrator's: a PDF under its own name, drawn as its pages.
    f("ai").direct(),
    f("aif").binary(),
    f("aifc").binary(),
    f("aiff").binary(),
    f("ait").direct(),
    f("amr").binary(),
    f("ani").direct().binary(),
    f("ape").binary(),
    f("apk").like("zip").flows().zip(),
    f("apks").like("zip").flows().zip(),
    f("apng").whole("image/apng").direct().binary(),
    f("appx").like("zip").flows().zip(),
    f("appxbundle").like("zip").flows().zip(),
    f("arw").direct().binary(),
    f("asciidoc").like("adoc").flows(),
    f("asf").thumb("video/x-ms-asf").binary(),
    f("au").binary(),
    f("avi").thumb("video/x-msvideo").binary(),
    f("avif").whole("image/avif").thumbed().direct().binary(),
    f("awb").binary(),
    f("azw").like("mobi").flows().binary(),
    f("azw3").like("mobi").flows().binary(),
    // BibTeX, drawn as its references.
    f("bib").flows(),
    f("blend").direct().binary(),
    f("blend1").direct().binary(),
    f("bmp").whole("image/bmp").thumbed().direct().binary(),
    f("bw").direct().binary(),
    f("bz2").binary(),
    // A Windows cabinet, listed from its own file entries.
    f("cab").flows().binary(),
    f("caf").binary(),
    f("cb7").like("7z").flows().binary(),
    f("cbr").like("rar").flows().binary(),
    f("cbt").like("tar").flows(),
    f("cbz").direct().binary(),
    f("cdr").direct().binary(),
    f("cer").like("crt").flows(),
    // Compiled HTML Help: its topics in its table of contents' order,
    // decompressed and drawn as pages are (`scour-doctext`).
    f("chm").flows().binary(),
    f("class").binary(),
    f("cr2").direct().binary(),
    f("cr3").direct().binary(),
    f("crl").like("crt").flows(),
    // A certificate, a chain, a key store or a request: who it is for, who
    // vouches, until when — a private key described, never shown.
    f("crt").flows(),
    f("crw").direct().binary(),
    f("crx").like("zip").flows().zip(),
    f("csr").like("crt").flows(),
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
    f("dcm").direct().binary(),
    f("dcr").direct().binary(),
    f("dds").direct(),
    // A Debian package: its control fields, and the files it installs.
    f("deb").flows().binary(),
    f("der").like("crt").flows().binary(),
    f("dex").binary(),
    f("dff").binary(),
    f("dib").direct().binary(),
    f("dicom").direct().binary(),
    f("divx").thumb("video/x-msvideo").binary(),
    // DjVu: scanned pages, counted from their chunks and drawn by
    // DjVuLibre's `ddjvu` where it is installed.
    f("djv").like("djvu").binary(),
    f("djvu").binary(),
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
    f("dsf").binary(),
    f("dv").thumb("video/dv").binary(),
    // AutoCAD's drawing and its template: the picture each keeps of itself.
    f("dwg").direct().binary(),
    f("dwt").direct().binary(),
    f("dxf").direct(),
    f("dylib").binary(),
    f("ear").like("zip").flows().zip(),
    f("edb").database().binary(),
    f("egg").like("zip").flows().zip(),
    // Windows' metafiles, and gzipped: their records played as SVG.
    f("emf").direct().binary(),
    // A message, drawn: who to whom, its body as a page, what is attached.
    f("eml").flows().extractor("eml"),
    f("emlx").like("eml").flows().extractor("eml"),
    f("emz").direct().binary(),
    f("eot").binary(),
    f("eps").direct(),
    f("epsf").direct(),
    f("epsi").direct(),
    // An e-book, drawn chapter by chapter in its reading order.
    f("epub").flows().zip(),
    f("erf").direct().binary(),
    f("exe").binary(),
    f("exr").direct().binary(),
    f("eyp").flows().zip(),
    f("f4v").streamed("video/mp4").thumbed().binary(),
    // FictionBook: its sections, poems, and the pictures it carries.
    f("fb2").flows(),
    f("fcstd").direct().binary(),
    f("fdb").database().binary(),
    f("ff").direct(),
    f("flac").streamed("audio/flac").binary(),
    f("flv").thumb("video/x-flv").binary(),
    // OpenDocument as one XML file, no zip: its words between its tags.
    f("fodp").like("fodt").converts().flows().here(),
    f("fods").like("fodt").converts().flows().here(),
    f("fodt").converts().flows().here(),
    f("geojson").flows().text_only(),
    f("geotiff").direct().binary(),
    f("gif").whole("image/gif").thumbed().direct().binary(),
    f("glb").like("gltf").flows().binary(),
    f("gltf").flows(),
    // A track, a route or places: drawn on a plain grid and measured.
    f("gpx").flows().text_only(),
    // An archive, drawn as what it holds; a gzip is read as a tar inside.
    f("gz").like("tar").flows().binary(),
    f("hdr").direct(),
    f("heic").thumb("image/heic").direct().binary(),
    f("heics").direct().binary(),
    f("heif").thumb("image/heif").direct().binary(),
    f("heifs").direct().binary(),
    f("hif").direct().binary(),
    // A page, drawn as its words: never its own markup, never its scripts.
    f("htm").like("html").flows().markup(),
    f("html").flows().markup(),
    f("iam").direct().binary(),
    f("ibd").database().binary(),
    f("ical").like("ics").flows().text_only(),
    f("icns").direct().binary(),
    f("ico").whole("image/x-icon").direct().binary(),
    // A calendar's events, and a contact card: each as a card, many as a table.
    f("ics").flows().text_only(),
    f("idw").direct().binary(),
    f("iiq").direct().binary(),
    // A disk image, a virtual machine's or a raw one: what it is, its
    // partitions and their file systems, read through its own map.
    f("img").flows().binary(),
    f("indd").direct().binary(),
    f("indt").direct().binary(),
    f("ipa").like("zip").flows().zip(),
    f("ipn").direct().binary(),
    f("ipt").direct().binary(),
    // A notebook: its cells, and what they printed.
    f("ipynb").flows(),
    // A CD or DVD image: its volume, and its tree as Rock Ridge, Joliet or
    // ISO 9660 name it.
    f("iso").flows().binary(),
    f("j2c").direct().binary(),
    f("j2k").direct().binary(),
    f("jar").like("zip").flows().zip(),
    f("jfi").whole("image/jpeg").direct().binary(),
    f("jfif").whole("image/jpeg").thumbed().direct(),
    f("jif").whole("image/jpeg").direct().binary(),
    f("jp2").direct().binary(),
    f("jpc").direct().binary(),
    f("jpe").whole("image/jpeg").direct().binary(),
    f("jpeg").whole("image/jpeg").thumbed().direct().binary(),
    f("jpf").direct().binary(),
    f("jpg").whole("image/jpeg").thumbed().direct().binary(),
    f("jpx").direct().binary(),
    f("jxl").thumb("image/jxl").direct().binary(),
    f("k25").direct().binary(),
    f("kar").like("mid").flows().binary(),
    f("kdc").direct().binary(),
    f("key").direct(),
    f("kml").flows().text_only(),
    f("kmz").flows().zip(),
    f("kra").direct().binary(),
    f("kth").direct().binary(),
    f("latex").like("tex").flows(),
    f("ldb").database().binary(),
    f("lib").binary(),
    // A Windows shortcut: where it points, and how it opens.
    f("lnk").flows().binary(),
    f("love").like("zip").flows().zip(),
    f("ltx").like("tex").flows(),
    f("lz4").binary(),
    f("m1v").thumb("video/mpeg").binary(),
    f("m2t").thumb("video/mp2t").binary(),
    f("m2ts").thumb("video/mp2t").binary(),
    f("m2v").thumb("video/mpeg").binary(),
    f("m4a").streamed("audio/mp4").binary(),
    f("m4b").streamed("audio/mp4").binary(),
    f("m4r").streamed("audio/mp4").binary(),
    f("m4v").streamed("video/mp4").thumbed(),
    f("man").flows().text_only(),
    f("markdown").like("md").flows(),
    f("max").direct().binary(),
    // A mailbox: its messages, one row each, read from the service.
    f("mbox").flows(),
    f("mcaddon").like("zip").flows().zip(),
    f("mcpack").like("zip").flows().zip(),
    f("mcworld").like("zip").flows().zip(),
    // Markdown, drawn as it reads: headings, lists, tables, code.
    f("md").flows(),
    f("mdb").flows().database().binary(),
    f("mdf").database().binary(),
    f("mdoc").like("man").flows().text_only(),
    f("mef").direct().binary(),
    f("mht").like("eml").flows().extractor("eml"),
    f("mhtml").like("eml").flows().extractor("eml"),
    // A MIDI file: a piano roll, its instruments and its words.
    f("mid").flows().binary(),
    f("midi").like("mid").flows().binary(),
    f("mk3d").streamed("video/x-matroska").thumbed().binary(),
    f("mka").binary(),
    f("mkv").streamed("video/x-matroska").thumbed().binary(),
    // A Kindle book: its cover, its facts and its text.
    f("mobi").flows().binary(),
    f("mobileconfig").like("plist").flows(),
    f("mos").direct().binary(),
    f("mov").streamed("video/quicktime").thumbed().binary(),
    f("mp2").binary(),
    f("mp3").streamed("audio/mpeg").binary(),
    f("mp4").streamed("video/mp4").thumbed().binary(),
    f("mpa").binary(),
    f("mpc").binary(),
    f("mpe").thumb("video/mpeg").binary(),
    f("mpeg").thumb("video/mpeg").binary(),
    f("mpg").thumb("video/mpeg").binary(),
    f("mpo").whole("image/jpeg").direct().binary(),
    f("mrw").direct().binary(),
    // An Outlook message: drawn as an e-mail is, its words handed over.
    f("msg").flows().extractor("msg"),
    f("msix").like("zip").flows().zip(),
    f("msixbundle").like("zip").flows().zip(),
    f("msu").like("cab").flows().binary(),
    f("mxf").thumb("application/mxf").binary(),
    f("myd").database().binary(),
    f("myi").database().binary(),
    f("ncx").markup(),
    f("ndf").database().binary(),
    f("nef").direct().binary(),
    f("nmbtemplate").direct().binary(),
    // A NumPy array and a bundle of them, as grids, read from the service.
    f("npy").flows().binary(),
    f("npz").flows().binary(),
    f("nrw").direct().binary(),
    f("nsf").database().binary(),
    f("numbers").direct().binary(),
    f("nupkg").like("zip").flows().zip(),
    f("nut").thumb("video/x-nut").binary(),
    // JATS, a journal article, as PubMed Central keeps it.
    f("nxml").flows(),
    f("o").binary(),
    // A compiled object, or a Wavefront model: drawn when its bytes are text.
    f("obj").flows().text_only().binary(),
    f("odc").direct().binary(),
    f("odf").direct().binary(),
    f("odg").direct().binary(),
    f("odi").direct().binary(),
    f("odp").converts().flows().here().zip(),
    f("ods").converts().flows().here().zip(),
    f("odt").converts().flows().here().zip(),
    // A model, or a file switched off by its name: drawn when it says OFF.
    f("off").flows().text_only(),
    f("oft").like("msg").flows().extractor("msg"),
    f("oga").streamed("audio/ogg"),
    f("ogg").streamed("audio/ogg").binary(),
    f("ogm").thumb("video/x-ogm+ogg").binary(),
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
    f("otc").like("ttf").flows().binary(),
    f("otf").like("ttf").flows().binary(),
    f("otg").direct().binary(),
    f("oti").direct().binary(),
    // OpenDocument's templates: its documents' containers.
    f("otp").like("odp").converts().flows().here().zip(),
    f("ots").like("ods").converts().flows().here().zip(),
    f("ott").like("odt").converts().flows().here().zip(),
    // XPS and OpenXPS: fixed pages, each written as SVG in the fonts the
    // document carries (`scour-xps`); a zip a content search reads the
    // pages' words in.
    f("oxps").zip(),
    f("oxt").like("zip").flows().zip(),
    f("p12").like("crt").flows().binary(),
    f("p7b").like("crt").flows(),
    f("p7c").like("crt").flows(),
    f("p7s").like("crt").flows(),
    f("pages").direct().binary(),
    f("pam").direct().binary(),
    f("parquet").binary(),
    f("pbm").direct().binary(),
    f("pcx").direct().binary(),
    f("pdb").binary(),
    f("pdf")
        .streamed("application/pdf")
        .thumbed()
        .extractor("pdf")
        .binary(),
    f("pef").direct().binary(),
    f("pem").like("crt").flows(),
    f("pfx").like("crt").flows().binary(),
    f("pgm").direct().binary(),
    f("pk3").like("zip").flows().zip(),
    f("pk4").like("zip").flows().zip(),
    // An Apple property list, binary or XML, as a tree of keys.
    f("plist").flows(),
    f("ply").flows().binary(),
    f("png").whole("image/png").thumbed().direct().binary(),
    f("pnm").direct().binary(),
    // Perl's documentation, drawn as perlpod lays it out.
    f("pod").flows(),
    f("pot").extractor("ppt"),
    f("potm").like("pptx").converts().flows().here().zip(),
    f("potx").like("pptx").converts().flows().here().zip(),
    f("ppm").direct().binary(),
    f("pps").like("ppt").converts().flows().extractor("ppt"),
    f("ppsm").like("pptx").converts().flows().here().zip(),
    f("ppsx").like("pptx").converts().flows().here().zip(),
    f("ppt").converts().flows().extractor("ppt"),
    f("pptm").like("pptx").converts().flows().here().zip(),
    f("pptx").converts().flows().here().zip(),
    f("prc").like("mobi").flows().binary(),
    f("procreate").direct().binary(),
    // Photoshop's: the flattened picture every file keeps beside its layers
    // (`scour-psd`), drawn by `scour-preview` for both faces. Not marked
    // binary: inside a zip a content search reads it as it did.
    f("psb").direct(),
    f("psd").direct(),
    f("pub").direct(),
    f("pyc").binary(),
    f("qcow").like("img").flows().binary(),
    f("qcow2").like("img").flows().binary(),
    f("qoi").direct().binary(),
    f("qt").streamed("video/quicktime").thumbed().binary(),
    f("ra").binary(),
    f("raf").direct().binary(),
    f("rar").flows().binary(),
    f("ras").direct().binary(),
    f("realm").database().binary(),
    f("rgba").direct().binary(),
    f("rgbe").direct().binary(),
    f("rle").direct(),
    f("rlib").binary(),
    f("rm").thumb("application/vnd.rn-realmedia").binary(),
    f("rmeta").binary(),
    f("rmi").like("mid").flows().binary(),
    f("rmvb").thumb("application/vnd.rn-realmedia-vbr").binary(),
    // An RPM package: its header's facts, and the files it installs.
    f("rpm").flows().binary(),
    // reStructuredText, drawn as it reads: titles, lists, tables, directives.
    f("rst").flows(),
    f("rtf").converts().flows().here(),
    f("rw2").direct().binary(),
    f("rwl").direct().binary(),
    f("sdf").database().binary(),
    f("sgi").direct().binary(),
    f("shp").flows().binary(),
    f("sketch").direct().binary(),
    f("sldasm").direct().binary(),
    f("slddrw").direct().binary(),
    f("sldprt").direct().binary(),
    f("so").binary(),
    f("spx").binary(),
    f("sqlite").flows().database().binary(),
    f("sqlite3").like("sqlite").flows().database(),
    f("sr2").direct().binary(),
    f("srf").direct().binary(),
    f("srw").direct().binary(),
    f("stc").like("ods").converts().flows().here().zip(),
    f("std").direct(),
    f("sti").like("odp").converts().flows().here().zip(),
    f("stl").flows().binary(),
    // Drawn by the window itself (resvg), sharp at any size: Windows has no
    // thumbnailer for it, and a desktop's `rsvg-convert` may not be there.
    f("stw").like("odt").converts().flows().here().zip(),
    f("sun").direct().binary(),
    f("svg").whole("image/svg+xml").thumbed().direct(),
    f("svgz").direct().binary(),
    f("sxc").like("ods").converts().flows().here().zip(),
    f("sxd").direct().binary(),
    f("sxi").like("odp").converts().flows().here().zip(),
    f("sxw").like("odt").converts().flows().here().zip(),
    f("tar").flows(),
    f("taz").like("tar").flows().binary(),
    f("tbz").like("tar").flows().binary(),
    f("tbz2").like("tar").flows().binary(),
    f("tcx").like("gpx").flows().text_only(),
    f("template").direct(),
    // LaTeX, read, not typeset: its sections, words, lists, tables, math as written.
    f("tex").flows(),
    // A Texinfo manual, drawn as makeinfo lays it out for a reader.
    f("texi").like("texinfo").flows(),
    f("texinfo").flows(),
    f("tga").direct().binary(),
    f("tgz").like("tar").flows(),
    f("tif").thumb("image/tiff").direct().binary(),
    f("tiff").thumb("image/tiff").direct().binary(),
    f("tlz").like("tar").flows().binary(),
    // A torrent: its hashes, its trackers and its files.
    f("torrent").flows(),
    f("tpic").direct().binary(),
    f("tsv").like("csv").flows(),
    f("tta").binary(),
    f("ttc").like("ttf").flows(),
    f("ttf").flows().binary(),
    f("txi").like("texinfo").flows(),
    f("txz").like("tar").flows().binary(),
    // Typst, its markup and elements drawn; its code is not run.
    f("typ").flows(),
    f("tzst").like("tar").flows().binary(),
    f("udeb").like("deb").flows().binary(),
    f("udf").here().zip(),
    f("vcard").like("vcf").flows().text_only(),
    f("vcf").flows().text_only(),
    f("vdi").like("img").flows().binary(),
    f("vhd").like("img").flows().binary(),
    f("vhdx").like("img").flows().binary(),
    f("vmdk").like("img").flows().binary(),
    f("vob").thumb("video/mpeg").binary(),
    f("voc").binary(),
    f("vsd").direct().binary(),
    f("vsdm").direct().binary(),
    f("vsdx").direct().binary(),
    f("vsix").like("zip").flows().zip(),
    f("vss").direct().binary(),
    f("vst").direct().binary(),
    f("vstm").direct().binary(),
    f("vstx").direct().binary(),
    f("w64").binary(),
    f("war").like("zip").flows().zip(),
    f("wasm").binary(),
    f("wav").streamed("audio/wav").binary(),
    f("weba").streamed("audio/webm").binary(),
    f("webloc").like("plist").flows(),
    f("webm").streamed("video/webm").thumbed().binary(),
    f("webp").whole("image/webp").thumbed().direct().binary(),
    f("whl").like("zip").flows().zip(),
    f("wma").binary(),
    f("wmf").direct().binary(),
    f("wmv").thumb("video/x-ms-wmv").binary(),
    f("wmz").direct().binary(),
    f("woff").binary(),
    f("woff2").binary(),
    f("wtv").thumb("video/x-ms-wtv").binary(),
    f("wv").binary(),
    f("x3f").direct().binary(),
    f("xapk").like("zip").flows().zip(),
    f("xbm").direct(),
    f("xcf").direct().binary(),
    f("xhtml").like("html").flows().markup(),
    f("xls").converts().flows().extractor("xls"),
    f("xlsb").like("xlsx").converts().flows().binary(),
    f("xlsm").like("xlsx").converts().flows().here().zip(),
    f("xlsx").converts().flows().here().zip(),
    f("xlt").like("xls").converts().flows().extractor("xls"),
    f("xltm").like("xlsx").converts().flows().here().zip(),
    f("xltx").like("xlsx").converts().flows().here().zip(),
    f("xmind").direct().binary(),
    f("xpi").like("zip").flows().zip(),
    f("xpm").direct(),
    f("xps").zip(),
    f("xyze").direct().binary(),
    f("xz").binary(),
    f("zip").flows().zip(),
    f("zst").binary(),
];
