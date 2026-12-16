//! What an entry is. One `stat` yields every field of [`Meta`] at once, so adding a
//! column costs nothing at scan time: it reads one more field of a syscall already
//! made.

use serde::{Deserialize, Serialize};

/// Which source produced an entry. Assigned by configuration order, stable for
/// the lifetime of an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceId(pub u32);

/// How a source names an entry so it can be found again: `(dev, ino)` on POSIX, the
/// path where nothing else is stable, a version token for an object store. The
/// filesystem source uses `PathHash` — a row is a *name*, and its identity is its path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Key {
    /// POSIX inode identity. Survives rename and move within a device.
    Inode { dev: u64, ino: u64 },
    /// A hash of the path. Identity dies with the name.
    PathHash(u64),
    /// Anything else the source can produce (an etag, a cloud file id).
    Opaque(Box<[u8]>),
}

/// A source-qualified entry identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntryId {
    pub source: SourceId,
    pub key: Key,
}

impl EntryId {
    pub fn inode(source: SourceId, dev: u64, ino: u64) -> Self {
        Self {
            source,
            key: Key::Inode { dev, ino },
        }
    }

    /// Identity derived from the path, which is what a filesystem entry has.
    pub fn path_hash(source: SourceId, path: &str) -> Self {
        Self {
            source,
            key: Key::PathHash(path_digest(source, path)),
        }
    }
}

/// A stable 64-bit digest of a source and a path: FxHash's finaliser inlined, since
/// this crate takes no dependencies. Eight bytes at a time, not one. It reaches the
/// index file, so changing it invalidates every index on disk.
pub fn path_digest(source: SourceId, path: &str) -> u64 {
    const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;
    let mut h: u64 = u64::from(source.0);
    for chunk in path.as_bytes().chunks(8) {
        let mut buf = [0u8; 8];
        buf[..chunk.len()].copy_from_slice(chunk);
        h = (h.rotate_left(5) ^ u64::from_le_bytes(buf)).wrapping_mul(SEED);
    }
    h
}

/// Everything measurable about an entry. All of it comes from one `stat`,
/// except `items`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub size: i64,
    /// Modification time, unix epoch seconds.
    pub mtime: i64,
    /// Birth time where the filesystem keeps one and `st_ctime` where it does not;
    /// creation time on Windows. The query language names it `dc:` on both.
    pub ctime: i64,
    /// Last access time. Most Linux systems mount with `relatime`, so this may
    /// lag by up to a day.
    pub atime: i64,
    /// `st_mode`: file type plus permission bits. Zero where unavailable.
    pub mode: i64,
    pub uid: i64,
    pub gid: i64,
    /// Space *allocated* on disk. Smaller than `size` for sparse files, larger
    /// for tiny ones because of block rounding.
    pub disk: i64,
    /// Entries directly inside a directory; `-1` for files and when unknown. Nothing
    /// writes anything else yet: one `stat` does not count children, and the walk
    /// builds a directory's row before it has seen them.
    pub items: i64,
    /// Names this file has — `st_nlink`, one for almost everything. A file with four
    /// names is four rows, so each carries `disk / links` and a sum over a tree is the
    /// space it occupies; that agrees with `du` on the total, not on which name pays.
    pub links: i64,
}

impl Meta {
    /// Nothing known: no stat was made, or it failed.
    pub const UNKNOWN: Self = Self {
        size: 0,
        mtime: 0,
        ctime: 0,
        atime: 0,
        mode: 0,
        uid: 0,
        gid: 0,
        disk: 0,
        items: -1,
        links: 1,
    };

    /// When the file came into being, if anything recorded it.
    #[cfg(unix)]
    fn birth(md: &std::fs::Metadata) -> Option<i64> {
        md.created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs() as i64)
    }

    /// Convert from `std::fs::Metadata`. `size` is forced to zero for a directory.
    pub fn from_std(md: &std::fs::Metadata, is_dir: bool) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                size: if is_dir { 0 } else { md.size() as i64 },
                mtime: md.mtime(),
                // Birth time where the filesystem keeps one, `st_ctime` only where it
                // does not: `st_ctime` equalled `mtime` on 95% of a sample here, which
                // is what made sorting by creation look dead.
                ctime: Self::birth(md).unwrap_or_else(|| md.ctime()),
                atime: md.atime(),
                mode: md.mode() as i64,
                uid: md.uid() as i64,
                gid: md.gid() as i64,
                disk: md.blocks() as i64 * 512,
                items: -1,
                links: md.nlink().max(1) as i64,
            }
        }
        #[cfg(not(unix))]
        {
            let secs = |t: std::io::Result<std::time::SystemTime>| -> i64 {
                t.ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            };
            Self {
                size: if is_dir { 0 } else { md.len() as i64 },
                mtime: secs(md.modified()),
                ctime: secs(md.created()),
                atime: secs(md.accessed()),
                mode: 0,
                uid: 0,
                gid: 0,
                // Not the allocated size: that needs GetCompressedFileSizeW, which
                // belongs in the source rather than here.
                disk: if is_dir { 0 } else { md.len() as i64 },
                items: -1,
                links: 1,
            }
        }
    }
}

/// One entry as a source produces it. `path` is always `/`-separated, on Windows too,
/// so everything above has one separator to reason about; converting back is the
/// source's job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub path: String,
    pub is_dir: bool,
    pub meta: Meta,
}

impl Entry {
    /// The final path component.
    pub fn name(&self) -> &str {
        match self.path.rfind('/') {
            Some(i) => &self.path[i + 1..],
            None => &self.path,
        }
    }

    /// The parent directory, without a trailing slash. Empty at the root.
    pub fn parent(&self) -> &str {
        match self.path.rfind('/') {
            Some(0) => "/",
            Some(i) => &self.path[..i],
            None => "",
        }
    }

    /// Lowercase extension without the dot. A directory has none — [`ext_of`] answers
    /// only the name question, and `Trabzon 2. Grup` is a folder, not a file of type
    /// ` grup`. A dot in a folder name is ordinary on a volume written from Windows.
    pub fn ext(&self) -> String {
        if self.is_dir {
            return String::new();
        }
        ext_of(self.name())
    }

    pub fn kind(&self) -> Kind {
        kind_of(self.is_dir, self.name(), self.meta.mode)
    }
}

/// The coarse category a row is drawn and filtered by. The numeric values are part of
/// the on-disk index format: never renumber a variant, never reuse a discriminant, and
/// bump `FORMAT` in `scour-index-native` when a number's meaning changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Nothing matched. The honest unknown, and about one entry in sixteen.
    File = 0,
    Dir = 1,
    /// Source a person wrote.
    Code = 2,
    Image = 3,
    /// A compressed or bundled archive of files.
    Archive = 4,
    /// Something a person reads.
    Doc = 5,
    /// Machine code the OS can load and run.
    Exec = 6,
    /// **Retired**, kept so a `media` search still reads an index written before
    /// [`Kind::Audio`] and [`Kind::Video`]. Never produced by [`kind_of`].
    Media = 7,
    Audio = 8,
    Video = 9,
    /// Machine-produced and tool-regenerable: deleting it costs time, not information.
    /// Half of every file on a developer's machine.
    Build = 10,
    /// Structured machine-readable content: serialisation, tabular data,
    /// schemas, databases, model weights, logs.
    Data = 11,
    /// Settings that change how a program behaves, plus certificates and keys.
    Config = 12,
    Font = 13,
    /// An installable app, library or extension package, or a disk/VM image.
    Package = 14,
}

impl Kind {
    /// Every kind, indexed by discriminant. [`Kind::Media`] is in here because
    /// an old index can still hold a 7; it is not in [`Kind::OFFERED`].
    pub const ALL: [Kind; 15] = [
        Kind::File,
        Kind::Dir,
        Kind::Code,
        Kind::Image,
        Kind::Archive,
        Kind::Doc,
        Kind::Exec,
        Kind::Media,
        Kind::Audio,
        Kind::Video,
        Kind::Build,
        Kind::Data,
        Kind::Config,
        Kind::Font,
        Kind::Package,
    ];

    /// The kinds a frontend offers, in the order a list should show them:
    /// what a person looks for first, then what a machine made.
    pub const OFFERED: [Kind; 14] = [
        Kind::Dir,
        Kind::Code,
        Kind::Doc,
        Kind::Image,
        Kind::Data,
        Kind::Config,
        Kind::Archive,
        Kind::Package,
        Kind::Exec,
        Kind::Audio,
        Kind::Video,
        Kind::Font,
        Kind::Build,
        Kind::File,
    ];

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn from_u8(v: u8) -> Option<Kind> {
        Kind::ALL.get(v as usize).copied()
    }

    /// The English message id for this kind, not a display string: a frontend passes
    /// it through a [`Catalog`](crate::text::Catalog) to get the user's language.
    pub fn msgid(self) -> &'static str {
        match self {
            Kind::File => "File",
            Kind::Dir => "Folder",
            Kind::Code => "Code",
            Kind::Image => "Image",
            Kind::Archive => "Archive",
            Kind::Doc => "Document",
            Kind::Exec => "Executable",
            Kind::Media => "Media",
            Kind::Audio => "Audio",
            Kind::Video => "Video",
            Kind::Build => "Build output",
            Kind::Data => "Data",
            Kind::Config => "Configuration",
            Kind::Font => "Font",
            Kind::Package => "Package",
        }
    }

    /// How this kind is spelled in a `kind:` term. Never [`Kind::msgid`]: a label may
    /// be two words and be translated, a token may be neither.
    pub fn token(self) -> &'static str {
        match self {
            Kind::File => "file",
            Kind::Dir => "folder",
            Kind::Code => "code",
            Kind::Image => "image",
            Kind::Archive => "archive",
            Kind::Doc => "doc",
            Kind::Exec => "exec",
            Kind::Media => "media",
            Kind::Audio => "audio",
            Kind::Video => "video",
            Kind::Build => "build",
            Kind::Data => "data",
            Kind::Config => "config",
            Kind::Font => "font",
            Kind::Package => "package",
        }
    }

    /// Parse the value of a `kind:` query term into the kinds it stands for. A set,
    /// because `media` means audio, video or the retired 7, and `text` is a group alias
    /// with no discriminant of its own. The input is expected already case-folded.
    pub fn from_name(folded: &str) -> Option<&'static [Kind]> {
        Some(match folded {
            "dir" | "folder" | "klasor" | "klasör" => &[Kind::Dir],
            "code" | "source" | "kod" | "kaynak" => &[Kind::Code],
            "image" | "img" | "pic" | "gorsel" | "görsel" | "resim" => &[Kind::Image],
            "archive" | "arsiv" | "arşiv" | "zip" => &[Kind::Archive],
            "package" | "pkg" | "paket" => &[Kind::Package],
            "extractable" | "packed" | "cikartilabilir" | "çikartilabilir" | "çıkartılabilir" => {
                &[Kind::Archive, Kind::Package]
            }
            "doc" | "document" | "belge" => &[Kind::Doc],
            // `bin` is here because it was accepted before the table split and
            // removing a spelling breaks a query somebody has written down.
            "exec"
            | "exe"
            | "bin"
            | "executable"
            | "calistirilabilir"
            | "çaliştirilabilir"
            | "çalıştırılabilir" => {
                &[Kind::Exec]
            }
            "audio" | "ses" | "muzik" | "müzik" => &[Kind::Audio],
            "video" | "film" => &[Kind::Video],
            "media" | "medya" => &[Kind::Audio, Kind::Video, Kind::Media],
            "build" | "derleme" | "cikti" | "çikti" | "çıktı" => &[Kind::Build],
            "data" | "veri" => &[Kind::Data],
            "config" | "conf" | "settings" | "ayar" | "yapilandirma" | "yapılandırma" => {
                &[Kind::Config]
            }
            "font" | "yazitipi" | "yazıtipi" => &[Kind::Font],
            "file" | "dosya" => &[Kind::File],
            // Everything a person reads or writes as text, in one word.
            "text" | "metin" => &[Kind::Code, Kind::Doc, Kind::Data, Kind::Config],
            _ => return None,
        })
    }
}

/// Every extension that means one thing, and what it means. Sorted and binary
/// searched, which `the_tables_are_sorted_and_hold_each_extension_once` enforces. An
/// extension belongs here only when it means one thing; `.obj` is left out.
const EXT_TABLE: &[(&str, Kind)] = &[
    ("1", Kind::Doc), // man page
    ("3ds", Kind::Image),
    ("3fr", Kind::Image),
    ("3g2", Kind::Video),
    ("3ga", Kind::Audio),
    ("3gp", Kind::Video),
    ("3mf", Kind::Image),
    ("7z", Kind::Archive),
    ("a", Kind::Build),
    ("aab", Kind::Package),
    ("aac", Kind::Audio),
    ("aar", Kind::Package),
    ("ac3", Kind::Audio),
    ("accdb", Kind::Data),
    ("adoc", Kind::Doc),
    ("afdesign", Kind::Image),
    ("afphoto", Kind::Image),
    ("afpub", Kind::Doc),
    ("ai", Kind::Image),
    ("aif", Kind::Audio),
    ("aifc", Kind::Audio),
    ("aiff", Kind::Audio),
    ("amr", Kind::Audio),
    ("ape", Kind::Audio),
    ("apk", Kind::Package),
    ("apks", Kind::Package),
    ("apng", Kind::Image),
    ("appimage", Kind::Exec),
    ("appx", Kind::Package),
    ("appxbundle", Kind::Package),
    ("arb", Kind::Data), // Flutter message catalogue
    ("arw", Kind::Image),
    ("asciidoc", Kind::Doc),
    ("asf", Kind::Video),
    ("asm", Kind::Code),
    ("ass", Kind::Doc), // subtitles
    ("au", Kind::Audio),
    ("avi", Kind::Video),
    ("avif", Kind::Image),
    ("avro", Kind::Data),
    ("awb", Kind::Audio),
    ("awk", Kind::Code),
    ("azw", Kind::Doc),
    ("azw3", Kind::Doc),
    ("bash", Kind::Code),
    ("bat", Kind::Exec),
    ("bc", Kind::Build), // LLVM bitcode
    ("bib", Kind::Doc),
    ("blend", Kind::Image),
    ("bmp", Kind::Image),
    ("bz2", Kind::Archive),
    ("c", Kind::Code),
    ("cab", Kind::Archive),
    ("caf", Kind::Audio),
    ("cb7", Kind::Archive),
    ("cbr", Kind::Archive),
    ("cbt", Kind::Archive),
    ("cbz", Kind::Archive),
    ("cc", Kind::Code),
    ("cdr", Kind::Image),
    ("cer", Kind::Config),
    ("cfg", Kind::Config),
    ("chm", Kind::Doc),
    ("cjs", Kind::Code),
    ("class", Kind::Build),
    ("clj", Kind::Code),
    ("cljs", Kind::Code),
    ("cmake", Kind::Code),
    ("cmd", Kind::Exec),
    ("com", Kind::Exec),
    ("comp", Kind::Code), // compute shader
    ("conf", Kind::Config),
    ("cpp", Kind::Code),
    ("cr", Kind::Code),
    ("cr2", Kind::Image),
    ("cr3", Kind::Image),
    ("crate", Kind::Package),
    ("crl", Kind::Config),
    ("crt", Kind::Config),
    ("crw", Kind::Image),
    ("crx", Kind::Package),
    ("cs", Kind::Code),
    ("csr", Kind::Config),
    ("css", Kind::Code),
    ("csv", Kind::Data),
    ("cur", Kind::Image),
    ("cxx", Kind::Code),
    ("d", Kind::Build), // make dependency list, not the D language
    ("dart", Kind::Code),
    ("dat", Kind::Data),
    ("db", Kind::Data),
    ("db3", Kind::Data),
    ("dbf", Kind::Data),
    ("dcr", Kind::Image),
    ("dds", Kind::Image),
    ("deb", Kind::Package),
    ("der", Kind::Config),
    ("dex", Kind::Build),
    ("dff", Kind::Audio),
    ("dib", Kind::Image),
    ("digest", Kind::Build),
    ("dill", Kind::Build), // Dart kernel
    ("divx", Kind::Video),
    ("djv", Kind::Doc),
    ("djvu", Kind::Doc),
    ("dll", Kind::Exec),
    ("dmg", Kind::Package),
    ("dng", Kind::Image),
    ("doc", Kind::Doc),
    ("docm", Kind::Doc),
    ("docx", Kind::Doc),
    ("dot", Kind::Doc),
    ("dotm", Kind::Doc),
    ("dotx", Kind::Doc),
    ("dsf", Kind::Audio),
    ("dtd", Kind::Data),
    ("dv", Kind::Video),
    ("dwg", Kind::Image),
    ("dwo", Kind::Build), // split DWARF
    ("dxf", Kind::Image),
    ("dylib", Kind::Exec),
    ("ear", Kind::Package),
    ("egg", Kind::Package),
    ("el", Kind::Code),
    ("emf", Kind::Image),
    ("eml", Kind::Doc),
    ("emz", Kind::Image),
    ("env", Kind::Config),
    ("eot", Kind::Font),
    ("eps", Kind::Image),
    ("epub", Kind::Doc),
    ("erf", Kind::Image),
    ("erl", Kind::Code),
    ("ex", Kind::Code),
    ("exe", Kind::Exec),
    ("exr", Kind::Image),
    ("exs", Kind::Code),
    ("f4v", Kind::Video),
    ("fb2", Kind::Doc),
    ("fcstd", Kind::Image),
    ("fish", Kind::Code),
    ("flac", Kind::Audio),
    ("flv", Kind::Video),
    ("fodp", Kind::Doc),
    ("fods", Kind::Doc),
    ("fodt", Kind::Doc),
    ("fon", Kind::Font),
    ("frag", Kind::Code), // fragment shader
    ("fs", Kind::Code),
    ("gcda", Kind::Build),
    ("gch", Kind::Build),
    ("gcno", Kind::Build),
    ("gem", Kind::Package),
    ("geojson", Kind::Data),
    ("geotiff", Kind::Image),
    ("gguf", Kind::Data),
    ("gif", Kind::Image),
    ("glb", Kind::Image),
    ("glsl", Kind::Code),
    ("gltf", Kind::Image),
    ("gn", Kind::Code),
    ("gni", Kind::Code),
    ("go", Kind::Code),
    ("gpx", Kind::Data),
    ("gradle", Kind::Code),
    ("groovy", Kind::Code),
    ("gz", Kind::Archive),
    ("h", Kind::Code),
    ("h5", Kind::Data),
    ("hcl", Kind::Code),
    ("hdr", Kind::Image),
    ("heic", Kind::Image),
    ("heics", Kind::Image),
    ("heif", Kind::Image),
    ("heifs", Kind::Image),
    ("hif", Kind::Image),
    ("hlsl", Kind::Code),
    ("hpp", Kind::Code),
    ("hrl", Kind::Code),
    ("hs", Kind::Code),
    ("htm", Kind::Doc),
    ("html", Kind::Doc),
    ("hxx", Kind::Code),
    ("icns", Kind::Image),
    ("ico", Kind::Image),
    ("ics", Kind::Data),
    ("idl", Kind::Code),
    ("iiq", Kind::Image),
    ("ilk", Kind::Build),
    ("img", Kind::Package), // disk image
    ("indd", Kind::Doc),
    ("ini", Kind::Config),
    ("ipa", Kind::Package),
    ("ipynb", Kind::Code),
    ("iso", Kind::Package),
    ("j2c", Kind::Image),
    ("j2k", Kind::Image),
    ("jar", Kind::Package),
    ("java", Kind::Code),
    ("jfi", Kind::Image),
    ("jfif", Kind::Image),
    ("jif", Kind::Image),
    ("jks", Kind::Config),
    ("jl", Kind::Code),
    ("jp2", Kind::Image),
    ("jpc", Kind::Image),
    ("jpe", Kind::Image),
    ("jpeg", Kind::Image),
    ("jpf", Kind::Image),
    ("jpg", Kind::Image),
    ("jpx", Kind::Image),
    ("js", Kind::Code),
    ("json", Kind::Data),
    ("jsonl", Kind::Data),
    ("jsx", Kind::Code),
    ("jxl", Kind::Image),
    ("k25", Kind::Image),
    ("kdc", Kind::Image),
    ("keystore", Kind::Config),
    ("kml", Kind::Data),
    ("kmz", Kind::Data),
    ("kra", Kind::Image),
    ("kt", Kind::Code),
    ("kts", Kind::Code),
    ("latex", Kind::Doc),
    ("less", Kind::Code),
    ("lib", Kind::Build),
    ("lock", Kind::Data),
    ("log", Kind::Data),
    ("love", Kind::Package),
    ("ltx", Kind::Doc),
    ("lua", Kind::Code),
    ("lz", Kind::Archive),
    ("lz4", Kind::Archive),
    ("lzma", Kind::Archive),
    ("m", Kind::Code), // Objective-C, and MATLAB; both are source
    ("m1v", Kind::Video),
    ("m2t", Kind::Video),
    ("m2ts", Kind::Video),
    ("m2v", Kind::Video),
    ("m3u", Kind::Audio),
    ("m3u8", Kind::Audio),
    ("m4a", Kind::Audio),
    ("m4b", Kind::Audio),
    ("m4r", Kind::Audio),
    ("m4v", Kind::Video),
    ("make", Kind::Code),
    ("map", Kind::Build), // source map
    ("markdown", Kind::Doc),
    ("mbox", Kind::Doc),
    ("mcaddon", Kind::Package),
    ("mcpack", Kind::Package),
    ("mcworld", Kind::Package),
    ("md", Kind::Doc),
    ("mdb", Kind::Data),
    ("mef", Kind::Image),
    ("metal", Kind::Code),
    ("mht", Kind::Doc),
    ("mhtml", Kind::Doc),
    ("mid", Kind::Audio),
    ("midi", Kind::Audio),
    ("mjs", Kind::Code),
    ("mk", Kind::Code),
    ("mk3d", Kind::Video),
    ("mka", Kind::Audio),
    ("mkv", Kind::Video),
    ("ml", Kind::Code),
    ("mli", Kind::Code),
    ("mm", Kind::Code),
    ("mo", Kind::Build), // compiled gettext catalogue
    ("mobi", Kind::Doc),
    ("mos", Kind::Image),
    ("mov", Kind::Video),
    ("mp2", Kind::Audio),
    ("mp3", Kind::Audio),
    ("mp4", Kind::Video),
    ("mpa", Kind::Audio),
    ("mpc", Kind::Audio),
    ("mpe", Kind::Video),
    ("mpeg", Kind::Video),
    ("mpg", Kind::Video),
    ("mpo", Kind::Image),
    ("mrw", Kind::Image),
    ("msg", Kind::Doc),
    ("msi", Kind::Exec),
    ("msix", Kind::Package),
    ("msixbundle", Kind::Package),
    ("msu", Kind::Package),
    ("mts", Kind::Code), // TypeScript module, not MPEG transport stream
    ("mxf", Kind::Video),
    ("nef", Kind::Image),
    ("nim", Kind::Code),
    ("nix", Kind::Code),
    ("npy", Kind::Data),
    ("npz", Kind::Data),
    ("nrw", Kind::Image),
    ("numbers", Kind::Doc),
    ("nupkg", Kind::Package),
    ("nut", Kind::Video),
    ("o", Kind::Build),
    ("odf", Kind::Doc),
    ("odg", Kind::Image),
    ("odp", Kind::Doc),
    ("ods", Kind::Doc),
    ("odt", Kind::Doc),
    ("oga", Kind::Audio),
    ("ogg", Kind::Audio),
    ("ogm", Kind::Video),
    ("ogv", Kind::Video),
    ("onnx", Kind::Data),
    ("opus", Kind::Audio),
    ("ora", Kind::Image),
    ("orf", Kind::Image),
    ("org", Kind::Doc),
    ("otc", Kind::Font),
    ("otf", Kind::Font),
    ("otp", Kind::Doc),
    ("ots", Kind::Doc),
    ("ott", Kind::Doc),
    ("oxps", Kind::Doc),
    ("oxt", Kind::Package),
    ("p12", Kind::Config),
    ("p7b", Kind::Config),
    ("p7c", Kind::Config),
    ("p7s", Kind::Config),
    ("pack", Kind::Data), // git packfile
    ("pages", Kind::Doc),
    ("pam", Kind::Image),
    ("parquet", Kind::Data),
    ("pbm", Kind::Image),
    ("pbxproj", Kind::Config),
    ("pcf", Kind::Font),
    ("pch", Kind::Build),
    ("pdb", Kind::Build), // debug symbols
    ("pdf", Kind::Doc),
    ("pef", Kind::Image),
    ("pem", Kind::Config),
    ("pfx", Kind::Config),
    ("pgm", Kind::Image),
    ("php", Kind::Code),
    ("pickle", Kind::Data),
    ("pk3", Kind::Package),
    ("pk4", Kind::Package),
    ("pkg", Kind::Package),
    ("pkl", Kind::Data),
    ("pl", Kind::Code),
    ("plist", Kind::Config),
    ("pls", Kind::Audio),
    ("ply", Kind::Image),
    ("pm", Kind::Code),
    ("png", Kind::Image),
    ("pnm", Kind::Image),
    ("po", Kind::Data), // message catalogue source
    ("pom", Kind::Config),
    ("pot", Kind::Data),
    ("potm", Kind::Doc),
    ("potx", Kind::Doc),
    ("ppm", Kind::Image),
    ("pps", Kind::Doc),
    ("ppsm", Kind::Doc),
    ("ppsx", Kind::Doc),
    ("ppt", Kind::Doc),
    ("pptm", Kind::Doc),
    ("pptx", Kind::Doc),
    ("procreate", Kind::Image),
    ("properties", Kind::Config),
    ("proto", Kind::Code),
    ("ps1", Kind::Code),
    ("psb", Kind::Image),
    ("psd", Kind::Image),
    ("pt", Kind::Data), // model weights
    ("pth", Kind::Data),
    ("py", Kind::Code),
    ("pyc", Kind::Build),
    ("pyi", Kind::Code),
    ("pyx", Kind::Code),
    ("qcow", Kind::Package),
    ("qcow2", Kind::Package),
    ("qm", Kind::Build), // compiled Qt catalogue
    ("qml", Kind::Code),
    ("qoi", Kind::Image),
    ("qt", Kind::Video),
    ("r", Kind::Code),
    ("ra", Kind::Audio),
    ("raf", Kind::Image),
    ("rar", Kind::Archive),
    ("raw", Kind::Image),
    ("rb", Kind::Code),
    ("realm", Kind::Data),
    ("resx", Kind::Data),
    ("rgbe", Kind::Image),
    ("rlib", Kind::Build),
    ("rm", Kind::Video),
    ("rmeta", Kind::Build),
    ("rmvb", Kind::Video),
    ("rpm", Kind::Package),
    ("rs", Kind::Code),
    ("rst", Kind::Doc),
    ("rtf", Kind::Doc),
    ("run", Kind::Exec),
    ("rw2", Kind::Image),
    ("rwl", Kind::Image),
    ("s", Kind::Code), // assembly
    ("safetensors", Kind::Data),
    ("sass", Kind::Code),
    ("scala", Kind::Code),
    ("scss", Kind::Code),
    ("sh", Kind::Code),
    ("shp", Kind::Data),
    ("sketch", Kind::Image),
    ("slint", Kind::Code),
    ("so", Kind::Exec),
    ("sol", Kind::Code),
    ("spx", Kind::Audio),
    ("sql", Kind::Code),
    ("sqlite", Kind::Data),
    ("sqlite3", Kind::Data),
    ("squashfs", Kind::Package),
    ("sr2", Kind::Image),
    ("srf", Kind::Image),
    ("srt", Kind::Doc),
    ("srw", Kind::Image),
    ("stl", Kind::Image),
    ("storyboard", Kind::Code),
    ("sub", Kind::Doc),
    ("svelte", Kind::Code),
    ("svg", Kind::Image),
    ("svgz", Kind::Image),
    ("swift", Kind::Code),
    ("tar", Kind::Archive),
    ("taz", Kind::Archive),
    ("tbz", Kind::Archive),
    ("tbz2", Kind::Archive),
    ("tcx", Kind::Data),
    ("tex", Kind::Doc),
    ("texi", Kind::Doc),
    ("texinfo", Kind::Doc),
    ("tf", Kind::Code),
    ("tga", Kind::Image),
    ("tgz", Kind::Archive),
    ("thrift", Kind::Code),
    ("tif", Kind::Image),
    ("tiff", Kind::Image),
    ("timestamp", Kind::Build),
    ("tlz", Kind::Archive),
    ("toml", Kind::Config),
    ("torrent", Kind::Data),
    ("tpic", Kind::Image),
    ("ts", Kind::Code), // TypeScript, not MPEG transport stream
    ("tsv", Kind::Data),
    ("tsx", Kind::Code),
    ("tta", Kind::Audio),
    ("ttc", Kind::Font),
    ("ttf", Kind::Font),
    ("txt", Kind::Doc),
    ("txz", Kind::Archive),
    ("typ", Kind::Doc),
    ("tzst", Kind::Archive),
    ("udeb", Kind::Package),
    ("udf", Kind::Doc), // UYAP document
    ("ui", Kind::Code), // Qt Designer / GTK Builder
    ("vb", Kind::Code),
    ("vcard", Kind::Data),
    ("vcf", Kind::Data),
    ("vdi", Kind::Package),
    ("vert", Kind::Code),
    ("vhd", Kind::Package),
    ("vhdx", Kind::Package),
    ("vim", Kind::Code),
    ("vmdk", Kind::Package),
    ("vob", Kind::Video),
    ("voc", Kind::Audio),
    ("vsdm", Kind::Doc),
    ("vsdx", Kind::Doc),
    ("vsix", Kind::Package),
    ("vstm", Kind::Doc),
    ("vstx", Kind::Doc),
    ("vtt", Kind::Doc),
    ("vue", Kind::Code),
    ("w64", Kind::Audio),
    ("war", Kind::Package),
    ("wasm", Kind::Exec),
    ("wat", Kind::Code),
    ("wav", Kind::Audio),
    ("weba", Kind::Audio),
    ("webm", Kind::Video),
    ("webp", Kind::Image),
    ("wgsl", Kind::Code),
    ("whl", Kind::Package),
    ("wit", Kind::Code),
    ("wma", Kind::Audio),
    ("wmf", Kind::Image),
    ("wmv", Kind::Video),
    ("wmz", Kind::Image),
    ("woff", Kind::Font),
    ("woff2", Kind::Font),
    ("wtv", Kind::Video),
    ("wv", Kind::Audio),
    ("x3f", Kind::Image),
    ("xapk", Kind::Package),
    ("xbm", Kind::Image),
    ("xcconfig", Kind::Config),
    ("xcf", Kind::Image),
    ("xhtml", Kind::Doc),
    ("xliff", Kind::Data),
    ("xls", Kind::Doc),
    ("xlsm", Kind::Doc),
    ("xlsx", Kind::Doc),
    ("xltm", Kind::Doc),
    ("xltx", Kind::Doc),
    ("xmind", Kind::Doc),
    ("xml", Kind::Data),
    ("xpi", Kind::Package),
    ("xpm", Kind::Image),
    ("xps", Kind::Doc),
    ("xsd", Kind::Data),
    ("xyze", Kind::Image),
    ("xz", Kind::Archive),
    ("yaml", Kind::Config),
    ("yml", Kind::Config),
    ("zig", Kind::Code),
    ("zip", Kind::Archive),
    ("zsh", Kind::Code),
    ("zst", Kind::Archive),
];

/// `.bin` is the documented exception to the rule above: it means three things, and
/// is [`Kind::Build`] because 65,569 on the measured corpus were all tool caches.
const BIN_IS_BUILD: (&str, Kind) = ("bin", Kind::Build);

/// Names with no extension at all, exactly as spelled. Sorted, like [`EXT_TABLE`].
const NAME_TABLE: &[(&str, Kind)] = &[
    (".bash_profile", Kind::Config),
    (".bashrc", Kind::Config),
    (".cargo-ok", Kind::Build),
    (".dockerignore", Kind::Config),
    (".editorconfig", Kind::Config),
    (".env", Kind::Config),
    (".gitattributes", Kind::Config),
    (".gitconfig", Kind::Config),
    (".gitignore", Kind::Config),
    (".gitmodules", Kind::Config),
    (".npmignore", Kind::Config),
    (".npmrc", Kind::Config),
    (".profile", Kind::Config),
    (".vimrc", Kind::Config),
    (".zshrc", Kind::Config),
    ("authors", Kind::Doc),
    ("brewfile", Kind::Code),
    ("contributors", Kind::Doc),
    ("gemfile", Kind::Code),
    ("install", Kind::Doc),
    ("justfile", Kind::Code),
    ("news", Kind::Doc),
    ("notice", Kind::Doc),
    ("pkgbuild", Kind::Code),
    ("procfile", Kind::Code),
    ("rakefile", Kind::Code),
    ("todo", Kind::Doc),
    ("vagrantfile", Kind::Code),
];

/// Names with no extension that only *begin* a known word: `license-mit`,
/// `readme.old`. Checked after the exact table; the first match in this order wins.
const NAME_PREFIX: &[(&str, Kind)] = &[
    ("changelog", Kind::Doc),
    ("changes", Kind::Doc),
    ("copying", Kind::Doc),
    ("dockerfile", Kind::Code),
    ("licence", Kind::Doc),
    ("license", Kind::Doc),
    ("makefile", Kind::Code),
    ("readme", Kind::Doc),
];

/// javadoc's fixed filenames: generated pages with no dot in their stem. Sorted.
const GENERATED_PAGES: &[&str] = &[
    "allclasses",
    "allclasses-frame",
    "allclasses-index",
    "allclasses-noframe",
    "allpackages-index",
    "constant-values",
    "deprecated-list",
    "element-list",
    "help-doc",
    "index-all",
    "member-search-index",
    "overview-frame",
    "overview-summary",
    "overview-tree",
    "package-frame",
    "package-search-index",
    "package-summary",
    "package-tree",
    "package-use",
    "serialized-form",
    "type-search-index",
];

/// Extension of a file name: folded as a name is searched, without the dot; a name
/// starting with a dot has none. Folded rather than lowercased because `ext:` is
/// folded too, or `ext:JPG` misses `photo.jpg` in a Turkish locale.
pub fn ext_of(name: &str) -> String {
    crate::text::Unaccented::of(ext_str(name))
}

/// The same extension, as spelled and without allocating, for a caller folding into
/// its own buffer. The rule for what counts as an extension lives here and only here.
pub fn ext_str(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 12 => ext,
        _ => "",
    }
}

/// Is this HTML page one a documentation tool wrote? A dot inside the stem says so:
/// 84.9% of 189,785 HTML files on the measured corpus had one, all sampled rustdoc or
/// dartdoc. javadoc's pages have no dot and are listed by name instead.
fn is_generated_page(name: &str, ext_len: usize) -> bool {
    let stem = &name[..name.len() - ext_len - 1];
    stem.contains('.')
        || GENERATED_PAGES
            .binary_search(&crate::text::DefaultFolder::of(stem).as_str())
            .is_ok()
}

fn table_lookup(table: &[(&str, Kind)], folded: &str) -> Option<Kind> {
    table
        .binary_search_by_key(&folded, |(k, _)| k)
        .ok()
        .map(|i| table[i].1)
}

/// Classify an entry, in this order: `is_dir` first — on macOS `.app` and `.xcodeproj`
/// are directories — then the extension, then the bare name exactly and by prefix, then
/// the executable bit, which never overrides an extension. `mode` of zero is unknown.
pub fn kind_of(is_dir: bool, name: &str, mode: i64) -> Kind {
    if is_dir {
        return Kind::Dir;
    }
    let ext = ext_str(name);
    if ext.is_empty() {
        // Folded rather than lowercased: `LİCENSE` has to reach `license` in a
        // Turkish locale, and `tolower` under `tr_TR` turns it into `lıcense`.
        let folded = crate::text::DefaultFolder::of(name);
        if let Some(k) = table_lookup(NAME_TABLE, &folded) {
            return k;
        }
        if let Some((_, k)) = NAME_PREFIX.iter().find(|(p, _)| folded.starts_with(p)) {
            return *k;
        }
    } else {
        let folded = crate::text::DefaultFolder::of(ext);
        if (folded == "html" || folded == "htm") && is_generated_page(name, ext.len()) {
            return Kind::Build;
        }
        if folded == BIN_IS_BUILD.0 {
            return BIN_IS_BUILD.1;
        }
        if let Some(k) = table_lookup(EXT_TABLE, &folded) {
            return k;
        }
    }
    if mode & 0o111 != 0 {
        return Kind::Exec;
    }
    Kind::File
}

/// Would *opening* this start a program rather than show it? Not [`kind_of`]: a shell
/// script is `Code` and still runs. The execute bit counts only where the name says
/// nothing — on an `ntfs3` mount with `fmask=0022` every file carries it.
pub fn runs_when_opened(name: &str, mode: i64) -> bool {
    if kind_of(false, name, mode) == Kind::Exec {
        return true;
    }
    let ext = crate::text::DefaultFolder::of(ext_str(name));
    matches!(
        ext.as_str(),
        // Executed by the desktop, or by the shell it hands them to.
        "desktop" | "sh" | "bash" | "zsh" | "ksh" | "fish" | "ps1"
        // Windows, where there is no bit to ask about.
        | "scr" | "lnk" | "vbs" | "wsf" | "jar"
    ) || (cfg!(windows) && WINDOWS_RUNS.contains(&ext.as_str()))
}

/// What Windows runs on a double-click and a Linux desktop opens in an editor:
/// Script Host's own (`js` `jse` `vbe` `wsh`), `mshta`'s `hta`, a control
/// panel item, a snap-in, a registry merge, an internet shortcut, a ClickOnce
/// application, an old program information file and an Explorer command.
/// Only there: on Linux a `.js` is somebody's code and opening it is reading it.
const WINDOWS_RUNS: &[&str] = &[
    "js",
    "jse",
    "vbe",
    "wsh",
    "hta",
    "cpl",
    "msc",
    "reg",
    "url",
    "application",
    "appref-ms",
    "pif",
    "scf",
    "inf",
    "msix",
    "appx",
    "msixbundle",
    "appxbundle",
    // An interpreter the file names, a help file's scripts, an add-in, a
    // document's macros, a troubleshooter and two shell files that fetch.
    "py",
    "pyw",
    "chm",
    "xll",
    "docm",
    "xlsm",
    "pptm",
    "diagcab",
    "settingcontent-ms",
    "library-ms",
];

/// Which of the two id tables to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    User,
    Group,
}

/// The name behind a numeric id, from this machine. Read once and kept: an export of
/// two million rows asks two million times. An id with no name answers as itself,
/// which is also what happens where the tables are absent, as on Windows.
pub fn owner_name(which: Owner, id: i64) -> String {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static USERS: OnceLock<HashMap<i64, String>> = OnceLock::new();
    static GROUPS: OnceLock<HashMap<i64, String>> = OnceLock::new();
    let table = |file: &str| -> HashMap<i64, String> {
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let mut f = line.split(':');
                let name = f.next()?.to_owned();
                let id = f.nth(1)?.parse::<i64>().ok()?;
                Some((id, name))
            })
            .collect()
    };
    let map = match which {
        Owner::User => USERS.get_or_init(|| table("/etc/passwd")),
        Owner::Group => GROUPS.get_or_init(|| table("/etc/group")),
    };
    if let Some(name) = map.get(&id) {
        return name.clone();
    }
    #[cfg(unix)]
    if let Some(name) = account::asked(which, id) {
        return name;
    }
    id.to_string()
}

/// An id the files do not name, asked of the C library: on a Mac every
/// person's own account is in the directory service and none is in
/// `/etc/passwd`, and on Linux NSS may know of more than the file. Each id is
/// asked once, and so is each that has no name.
#[cfg(unix)]
mod account {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::sync::Mutex;

    use super::Owner;

    const FIRST: usize = 4096;
    const MOST: usize = 1 << 20;

    pub(super) fn asked(which: Owner, id: i64) -> Option<String> {
        static ASKED: Mutex<Option<HashMap<(bool, i64), Option<String>>>> = Mutex::new(None);
        let key = (which == Owner::User, id);
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        let asked = asked.get_or_insert_with(HashMap::new);
        if let Some(known) = asked.get(&key) {
            return known.clone();
        }
        let name = u32::try_from(id).ok().and_then(|id| match which {
            Owner::User => user(id),
            Owner::Group => group(id),
        });
        asked.insert(key, name.clone());
        name
    }

    fn user(id: u32) -> Option<String> {
        let mut buf = vec![0 as libc::c_char; FIRST];
        loop {
            // SAFETY: a zeroed struct of pointers and numbers, filled in by the call.
            let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
            let mut found: *mut libc::passwd = std::ptr::null_mut();
            // SAFETY: every pointer is to a live local and the buffer's length
            // is its own; the name it fills stays in that buffer.
            let rc = unsafe {
                libc::getpwuid_r(id, &mut entry, buf.as_mut_ptr(), buf.len(), &mut found)
            };
            if rc == libc::ERANGE && buf.len() < MOST {
                buf.resize(buf.len() * 4, 0);
                continue;
            }
            if rc != 0 || found.is_null() || entry.pw_name.is_null() {
                return None;
            }
            // SAFETY: a NUL-terminated string inside `buf`, which is alive.
            let name = unsafe { CStr::from_ptr(entry.pw_name) };
            return Some(name.to_string_lossy().into_owned());
        }
    }

    fn group(id: u32) -> Option<String> {
        let mut buf = vec![0 as libc::c_char; FIRST];
        loop {
            // SAFETY: as in `user`.
            let mut entry: libc::group = unsafe { std::mem::zeroed() };
            let mut found: *mut libc::group = std::ptr::null_mut();
            // SAFETY: as in `user`.
            let rc = unsafe {
                libc::getgrgid_r(id, &mut entry, buf.as_mut_ptr(), buf.len(), &mut found)
            };
            if rc == libc::ERANGE && buf.len() < MOST {
                buf.resize(buf.len() * 4, 0);
                continue;
            }
            if rc != 0 || found.is_null() || entry.gr_name.is_null() {
                return None;
            }
            // SAFETY: as in `user`.
            let name = unsafe { CStr::from_ptr(entry.gr_name) };
            return Some(name.to_string_lossy().into_owned());
        }
    }
}

/// Permission bits in `drwxr-xr-x` form. Empty when `mode` is zero.
pub fn mode_string(mode: i64) -> String {
    if mode == 0 {
        return String::new();
    }
    let m = mode as u32;
    let type_ch = match m & 0o170000 {
        0o040000 => b'd',
        0o120000 => b'l',
        0o060000 => b'b',
        0o020000 => b'c',
        0o010000 => b'p',
        0o140000 => b's',
        _ => b'-',
    };
    let mut b = [b'-'; 10];
    b[0] = type_ch;
    for (i, shift) in [6, 3, 0].into_iter().enumerate() {
        let bits = (m >> shift) & 0o7;
        let base = 1 + i * 3;
        if bits & 0o4 != 0 {
            b[base] = b'r';
        }
        if bits & 0o2 != 0 {
            b[base + 1] = b'w';
        }
        if bits & 0o1 != 0 {
            b[base + 2] = b'x';
        }
    }
    // setuid, setgid and sticky turn the matching `x` into s/S or t/T.
    for (bit, idx, set, unset) in [
        (0o4000u32, 3usize, b's', b'S'),
        (0o2000, 6, b's', b'S'),
        (0o1000, 9, b't', b'T'),
    ] {
        if m & bit != 0 {
            b[idx] = if b[idx] == b'x' { set } else { unset };
        }
    }
    String::from_utf8_lossy(&b).into_owned()
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
mod birth_tests {
    use super::Meta;

    /// `dc:` is when the file was born, not when it last changed. `st_ctime` moves on
    /// a chmod, a rename or a new link, so for a file written once it is the
    /// modification time again — 95% of a sample here had the two equal.
    #[test]
    fn changing_a_file_does_not_change_when_it_was_created() {
        use std::os::unix::fs::PermissionsExt;

        let path = std::env::temp_dir().join("scour-birth-probe");
        std::fs::write(&path, b"hello").expect("write");
        let born = Meta::from_std(&std::fs::metadata(&path).expect("stat"), false).ctime;

        // A second, because these are whole seconds: inside one, nothing moves.
        std::thread::sleep(std::time::Duration::from_millis(1_100));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");

        let after = std::fs::metadata(&path).expect("stat");
        let now = Meta::from_std(&after, false).ctime;
        let _ = std::fs::remove_file(&path);

        // Only where the filesystem keeps a birth time; where it does not, `st_ctime`
        // is the fallback and moving is correct.
        if Meta::birth(&after).is_none() {
            eprintln!("no birth time here; `st_ctime` is the fallback and it moved, as it should");
            return;
        }
        assert_eq!(born, now, "a chmod is not a new file");
        assert!(
            {
                use std::os::unix::fs::MetadataExt;
                after.ctime() > now
            },
            "the status-change time did move, so the test moved something"
        );
    }
}
