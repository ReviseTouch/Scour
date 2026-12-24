//! Every field the language has, written down once.
//!
//! The parser, the highlighter, the completions and the reference all read this
//! table. A field that is not here does not exist anywhere; a field that is here
//! is offered to the user and understood when they type it.

use scour_core::Kind;

use crate::parse::split_cmp;
use crate::time::parse_time_value;

/// What a field does with the text after its colon.
///
/// Tells the highlighter whether a value is usable: `size:abc` is a search for
/// the literal text "size:abc".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// Any text, folded and matched. Empty is not useful but not an error.
    Text,
    /// A path. Empty is refused: a scope that matches nothing is not a scope.
    Path,
    /// A list of extensions separated by `;`, each with an optional dot.
    Ext,
    /// An optional comparison and a size with a binary unit.
    Size,
    /// A relative window, a calendar day, or either with a comparison.
    Time,
    /// One of the names in [`Kind::from_name`], or several separated by `;`.
    Kind,
    /// Nothing at all: `file:` and `folder:` are complete as written.
    Nothing,
}

impl Takes {
    /// Whether `;` separates values inside this field rather than ending the term.
    pub const fn is_list(self) -> bool {
        matches!(self, Self::Ext | Self::Kind)
    }
}

/// One field: its canonical spelling, what else it answers to, and what it
/// accepts.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    /// The spelling the reference and the completions use.
    pub name: &'static str,
    /// Everything else that means the same thing, including the Turkish
    /// spellings. Folded before comparison, so case never appears here.
    pub aliases: &'static [&'static str],
    pub takes: Takes,
    /// One line of English, a message id.
    pub about: &'static str,
    /// What to show someone who has typed the field; empty when it takes nothing.
    pub example: &'static str,
}

/// The language, as data.
pub const FIELDS: &[Field] = &[
    Field {
        name: "ext",
        aliases: &[],
        takes: Takes::Ext,
        about: "extension is this, or any of these separated by ;",
        example: "ext:pdf",
    },
    Field {
        name: "path",
        aliases: &[],
        takes: Takes::Text,
        about: "the whole path contains this",
        example: "path:src/api",
    },
    Field {
        name: "under",
        // Not `altında`: folding maps both i's to one letter, so it arrives
        // spelled `altinda`.
        aliases: &["in", "altinda"],
        takes: Takes::Path,
        about: "anywhere below this folder, at any depth; ~ is your home",
        example: "under:~/Projects",
    },
    Field {
        name: "parent",
        aliases: &["child", "children"],
        takes: Takes::Path,
        about: "directly inside this folder, one level down",
        example: "parent:/etc",
    },
    Field {
        name: "file",
        aliases: &["files"],
        takes: Takes::Nothing,
        about: "files only",
        example: "",
    },
    Field {
        name: "folder",
        aliases: &["folders", "dir"],
        takes: Takes::Nothing,
        about: "folders only",
        example: "",
    },
    Field {
        name: "size",
        aliases: &[],
        takes: Takes::Size,
        about: "size, in binary units, with an optional comparison",
        example: "size:>1mb",
    },
    Field {
        name: "kind",
        aliases: &["type", "tur", "tür"],
        takes: Takes::Kind,
        about: "one broad type of file",
        example: "kind:image",
    },
    Field {
        name: "dm",
        aliases: &["modified"],
        takes: Takes::Time,
        about: "when it was last modified",
        example: "dm:7d",
    },
    Field {
        name: "dc",
        aliases: &["created"],
        takes: Takes::Time,
        about: "when it was created",
        example: "dc:2026-01-31",
    },
    Field {
        name: "da",
        aliases: &["accessed"],
        takes: Takes::Time,
        about: "when it was last read",
        example: "da:>2026-01-01",
    },
    Field {
        name: "content",
        aliases: &["text", "icerik", "içerik"],
        takes: Takes::Text,
        about: "the file's contents hold this text; the files are read to find out",
        example: "content:invoice",
    },
    Field {
        name: "zip",
        aliases: &["arsivde", "arşivde"],
        takes: Takes::Nothing,
        about: "only entries inside real .zip archives",
        example: "",
    },
    Field {
        name: "inzip",
        aliases: &["zipte", "ziponly"],
        takes: Takes::Nothing,
        about: "only entries inside real .zip archives",
        example: "",
    },
    Field {
        name: "withzip",
        aliases: &["allzip", "arsivdahil", "arşivdahil"],
        takes: Takes::Nothing,
        about: "also search inside real .zip archives",
        example: "",
    },
    Field {
        name: "mine",
        aliases: &["own", "benim"],
        takes: Takes::Nothing,
        about: "your own files, without the system's and what programs keep for themselves",
        example: "",
    },
    Field {
        name: "all",
        aliases: &["everywhere", "tumu", "tümü"],
        takes: Takes::Nothing,
        about: "the whole system, whatever the search is set to",
        example: "",
    },
    // ---- what a filesystem knows and nothing else does --------------------
    // `kind:` is what a file is (a document, an image); `node:` is what the
    // filesystem made it — only `node:` tells a symlink from what it points at.
    Field {
        name: "node",
        aliases: &["dugum"],
        takes: Takes::Text,
        about: "what the filesystem made it: f file, d folder, l symlink, s socket, p fifo, b block, c char",
        example: "node:l",
    },
    Field {
        name: "perm",
        aliases: &["mode", "izin"],
        takes: Takes::Text,
        about: "permission bits: 644 exactly, -200 all of these, /222 any of these",
        example: "perm:644",
    },
    Field {
        name: "suid",
        aliases: &[],
        takes: Takes::Nothing,
        about: "runs as its owner",
        example: "",
    },
    Field {
        name: "sgid",
        aliases: &[],
        takes: Takes::Nothing,
        about: "runs as its group",
        example: "",
    },
    Field {
        name: "sticky",
        aliases: &[],
        takes: Takes::Nothing,
        about: "only the owner may delete what is inside",
        example: "",
    },
    Field {
        name: "ww",
        aliases: &["writable"],
        takes: Takes::Nothing,
        about: "anyone may write to it",
        example: "",
    },
    Field {
        name: "user",
        aliases: &["owner"],
        takes: Takes::Text,
        about: "owned by this user, by name or by number",
        // A name is looked up on Unix alone; elsewhere it is no owner.
        example: if cfg!(unix) { "user:root" } else { "user:1000" },
    },
    Field {
        name: "group",
        aliases: &[],
        takes: Takes::Text,
        about: "owned by this group, by name or by number",
        // Group 0 is `wheel` on a Mac, and there is no `root` there.
        example: if cfg!(target_os = "macos") {
            "group:wheel"
        } else if cfg!(unix) {
            "group:root"
        } else {
            "group:1000"
        },
    },
    Field {
        name: "depth",
        aliases: &["derinlik"],
        takes: Takes::Size,
        about: "how many components the path has, counted from the root; a bare number means exactly",
        example: "depth:<=4",
    },
    Field {
        name: "regex",
        aliases: &["re"],
        takes: Takes::Text,
        about: "the name matches this regular expression",
        example: "regex:^[0-9]{4}-",
    },
    Field {
        name: "fuzzy",
        aliases: &["typo", "benzer"],
        takes: Takes::Text,
        about: "the name contains this, give or take a typing mistake",
        example: "fuzzy:raporr",
    },
    Field {
        name: "letters",
        aliases: &["harfler"],
        takes: Takes::Text,
        about: "the name has these letters in this order, with anything between",
        example: "letters:scrgui",
    },
    // ---- Everything's spellings ------------------------------------------
    // Its documented names for questions this index can answer. `dupe:` and the
    // Windows `attrib:` letters are absent rather than approximated.
    Field {
        name: "empty",
        aliases: &["bos"],
        takes: Takes::Nothing,
        about: "nothing in it: a file of no bytes, or a folder with no entries",
        example: "",
    },
    Field {
        name: "startwith",
        aliases: &["startswith", "prefix"],
        takes: Takes::Text,
        about: "the name begins with this",
        example: "startwith:IMG_",
    },
    Field {
        name: "endwith",
        aliases: &["endswith", "suffix"],
        takes: Takes::Text,
        about: "the name ends with this",
        example: "endwith:.pdf",
    },
    Field {
        name: "len",
        aliases: &["namelen"],
        takes: Takes::Size,
        about: "how many characters the name has",
        example: "len:>40",
    },
    Field {
        name: "case",
        aliases: &["cased"],
        takes: Takes::Text,
        about: "the name contains this, spelled exactly like this",
        example: "case:README",
    },
    // The type macros, which are `kind:` under other names.
    Field {
        name: "audio",
        aliases: &["ses"],
        takes: Takes::Nothing,
        about: "sound files",
        example: "",
    },
    Field {
        name: "video",
        aliases: &[],
        takes: Takes::Nothing,
        about: "video files",
        example: "",
    },
    Field {
        name: "pic",
        aliases: &["image", "gorsel"],
        takes: Takes::Nothing,
        about: "pictures",
        example: "",
    },
    Field {
        name: "doc",
        aliases: &["belge"],
        takes: Takes::Nothing,
        about: "documents",
        example: "",
    },
    Field {
        name: "exe",
        aliases: &[],
        takes: Takes::Nothing,
        about: "programs",
        example: "",
    },
    // Not a type: what a face lists above the files as applications, and
    // here the program files of this system, which a person may run.
    Field {
        name: "app",
        aliases: &["apps", "uygulama"],
        takes: Takes::Nothing,
        about: "applications: the system's own, and program files that can be started",
        example: "",
    },
    Field {
        name: "archive",
        aliases: &["arsiv", "arşiv"],
        takes: Takes::Nothing,
        about: "archives",
        example: "",
    },
    Field {
        name: "pkg",
        aliases: &["package", "paket"],
        takes: Takes::Nothing,
        about: "packages and disk images",
        example: "",
    },
];

/// A type in two keystrokes: a letter and a colon, and nothing after it. A
/// field name is otherwise two letters at least, so `d:\x` stays a path on
/// Windows; a bare `d:` found nothing there, since no name holds a colon.
pub const SHORT_KINDS: &[(char, &str)] = &[
    ('v', "video"),
    ('i', "image"),
    ('d', "doc"),
    ('z', "archive"),
    // Sound, ses: `a:` is the applications'.
    ('s', "audio"),
    ('e', "exec"),
];

/// The applications in two keystrokes: `a:` is `app:`, as `v:` is the videos.
pub const SHORT_APP: char = 'a';

/// The letter of `term` (`!` already off) when it is a letter and a colon
/// and nothing after it, folded: `V:` is `v`, `İ:` and `I:` are `i`.
fn short_letter(term: &str) -> Option<char> {
    let mut chars = term.chars();
    let (letter, colon, rest) = (chars.next()?, chars.next()?, chars.next());
    if colon != ':' || rest.is_some() {
        return None;
    }
    match letter {
        'İ' | 'I' | 'ı' => Some('i'),
        c => c.to_lowercase().next(),
    }
}

/// The kind `term` (`!` already off) stands for when it is one of
/// [`SHORT_KINDS`]: `v:` or `V:`, and `İ:` or `I:` for pictures.
pub fn short_kind(term: &str) -> Option<&'static str> {
    let letter = short_letter(term)?;
    SHORT_KINDS
        .iter()
        .find(|(c, _)| *c == letter)
        .map(|(_, kind)| *kind)
}

/// The words after [`SHORT_APP`]'s colon (`!` already off): `a:krita` is
/// `app:krita`. Not a slash: `a:\x` and `a:/x` are a drive's paths.
pub fn short_app_words(term: &str) -> Option<&str> {
    let mut chars = term.char_indices();
    let (_, letter) = chars.next()?;
    let (at, colon) = chars.next()?;
    if colon != ':' || !letter.to_lowercase().eq([SHORT_APP]) {
        return None;
    }
    let rest = &term[at + 1..];
    (!rest.is_empty() && !rest.starts_with(['\\', '/'])).then_some(rest)
}

/// Whether `term` (`!` already off) is [`SHORT_APP`], `a:` or `A:`.
pub fn short_app(term: &str) -> bool {
    short_letter(term) == Some(SHORT_APP)
}

/// The extensions `term` (`!` already off) stands for when it is `:.pdf`, or
/// `:.pdf;docx`: `ext:` in two keystrokes less, as typed. The colon is what
/// makes it one: a bare `.config` is a hidden folder's name, not a type.
pub fn short_ext(term: &str) -> Option<String> {
    let rest = term.strip_prefix(":.")?;
    let ok = |e: &str| {
        !e.is_empty()
            && e.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
    };
    let exts: Vec<&str> = rest.split(';').map(|e| e.trim_start_matches('.')).collect();
    exts.iter().all(|e| ok(e)).then(|| exts.join(";"))
}

/// The values `kind:` accepts, in display order, spelled as [`Kind::from_name`]
/// wants them and not as [`Kind::msgid`] does, so a completion always parses.
/// `media` still parses but is not offered.
pub const KIND_VALUES: &[&str] = &[
    "folder", "code", "doc", "image", "data", "config", "archive", "package", "exec", "audio",
    "video", "font", "build", "file",
];

/// Common time values, for the same reason.
pub const TIME_VALUES: &[&str] = &["today", "yesterday", "7d", "30d", "1y"];

/// Find a field by any of its spellings. The name must already be folded.
pub fn lookup(folded: &str) -> Option<&'static Field> {
    FIELDS
        .iter()
        .find(|f| f.name == folded || f.aliases.contains(&folded))
}

/// Can this field use this value as written?
///
/// Calls the same value parsers the parser does, so a value that colours as
/// usable is one that will be used.
pub fn accepts(field: &Field, folded_value: &str, now: i64) -> bool {
    // `a..b`, read by the parser as two comparisons: each end that is there
    // must be one. Taken for a single value, a range the search reads fine
    // was coloured as a mistake.
    if matches!(field.takes, Takes::Size | Takes::Time)
        && let Some((lo, hi)) = folded_value.split_once("..")
    {
        let one = |v: &str| match field.takes {
            Takes::Size => parse_size_value(v).is_some(),
            _ => parse_time_value(v, now).is_some(),
        };
        return !(lo.is_empty() && hi.is_empty())
            && (lo.is_empty() || one(lo))
            && (hi.is_empty() || one(hi));
    }
    match field.takes {
        Takes::Nothing => true,
        Takes::Text => !folded_value.is_empty(),
        Takes::Path => !folded_value.is_empty(),
        Takes::Ext => folded_value
            .split(';')
            .map(|e| e.trim_start_matches('.'))
            .any(|e| !e.is_empty()),
        Takes::Size => parse_size_value(folded_value).is_some(),
        Takes::Time => parse_time_value(folded_value, now).is_some(),
        Takes::Kind => parse_kinds(folded_value).is_some(),
    }
}

/// Parse one or more `;`-separated kind names, ignoring trailing or doubled `;`.
pub(crate) fn parse_kinds(folded_value: &str) -> Option<Vec<Kind>> {
    let mut out = Vec::new();
    for part in folded_value.split(';').filter(|p| !p.is_empty()) {
        for &k in Kind::from_name(part)? {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The numeric half of `size:`, without building a [`Match`](scour_core::Match).
pub(crate) fn parse_size_value(v: &str) -> Option<i64> {
    let (_, rest) = split_cmp(v);
    let rest = rest.trim();
    let (num, mult) = if let Some(n) = rest.strip_suffix("tb") {
        (n, 1024_i64.pow(4))
    } else if let Some(n) = rest.strip_suffix("gb") {
        (n, 1024_i64.pow(3))
    } else if let Some(n) = rest.strip_suffix("mb") {
        (n, 1024 * 1024)
    } else if let Some(n) = rest.strip_suffix("kb") {
        (n, 1024)
    } else if let Some(n) = rest.strip_suffix('b') {
        (n, 1)
    } else {
        (rest, 1)
    };
    let value: f64 = num.trim().parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let bytes = value * mult as f64;
    if bytes > i64::MAX as f64 {
        return None;
    }
    Some(bytes as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_is_unique() {
        let mut seen: Vec<&str> = Vec::new();
        for f in FIELDS {
            for name in std::iter::once(&f.name).chain(f.aliases) {
                assert!(!seen.contains(name), "{name} is listed twice");
                seen.push(name);
            }
        }
    }

    #[test]
    fn every_spelling_is_already_folded() {
        // The table is compared against folded input; a capital never matches.
        for f in FIELDS {
            for name in std::iter::once(&f.name).chain(f.aliases) {
                assert_eq!(
                    *name,
                    scour_core::DefaultFolder::of(name),
                    "{name} is not in folded form"
                );
            }
        }
    }

    #[test]
    fn every_offered_kind_value_parses() {
        // A completion the parser reads as plain text is worse than none.
        for v in KIND_VALUES {
            assert!(Kind::from_name(v).is_some(), "kind:{v} does not parse");
        }
    }

    #[test]
    fn every_example_uses_its_own_field() {
        for f in FIELDS {
            if f.example.is_empty() {
                continue;
            }
            assert!(
                f.example.starts_with(&format!("{}:", f.name)),
                "{} has an example for a different field",
                f.name
            );
        }
    }

    #[test]
    fn accepts_agrees_with_the_parser_about_bad_values() {
        let size = lookup("size").unwrap();
        assert!(accepts(size, "1mb", 0));
        assert!(accepts(size, ">1mb", 0));
        assert!(!accepts(size, "abc", 0), "size:abc falls back to text");
        let kind = lookup("kind").unwrap();
        assert!(accepts(kind, "image", 0));
        assert!(!accepts(kind, "zurna", 0), "kind:zurna falls back to text");
        let under = lookup("under").unwrap();
        assert!(!accepts(under, "", 0), "an empty scope is not a scope");
    }

    /// `a..b` is read by the parser as two comparisons; it is not a mistake
    /// to be coloured as one (the window hid its narrowing line for it).
    #[test]
    fn a_range_is_accepted_when_its_ends_are() {
        let dm = lookup("dm").unwrap();
        assert!(accepts(dm, "2026-10-15..2026-11-20", 0));
        assert!(accepts(dm, "..2026-11-20", 0));
        assert!(accepts(dm, "2026-10-15..", 0));
        assert!(!accepts(dm, "..", 0));
        assert!(!accepts(dm, "2026-10-15..zurna", 0));
        let size = lookup("size").unwrap();
        assert!(accepts(size, "1mb..10mb", 0));
        assert!(!accepts(size, "1mb..çok", 0));
    }

    #[test]
    fn turkish_spellings_resolve() {
        use scour_core::DefaultFolder;
        assert_eq!(lookup("tür").map(|f| f.name), Some("kind"));
        assert_eq!(lookup("içerik").map(|f| f.name), Some("content"));
        // `ü` and `ç` survive folding and must be listed; `ı` does not.
        assert_eq!(
            lookup(&DefaultFolder::of("altında")).map(|f| f.name),
            Some("under")
        );
    }

    #[test]
    fn field_names_are_case_insensitive() {
        use scour_core::DefaultFolder;
        assert_eq!(
            lookup(&DefaultFolder::of("sizE")).map(|f| f.name),
            Some("size")
        );
        assert_eq!(
            lookup(&DefaultFolder::of("EXT")).map(|f| f.name),
            Some("ext")
        );
    }
}
