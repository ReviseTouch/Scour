use crate::answer::{Asked, Documents, answer, flow};
use crate::{Look, office};
use scour_flow::Flow;
use std::path::{Path, PathBuf};

/// A reader that says the same of every document.
struct Says(&'static str, usize);

impl Documents for Says {
    fn words(&self, _: &Path) -> Option<String> {
        Some(self.0.repeat(self.1))
    }
    fn flow(&self, _: &Path) -> Result<Flow, String> {
        Err(self.0.to_owned())
    }
}

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scour-answer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn ask(path: &Path, plays: &'static str, documents: Option<&dyn Documents>) -> Look {
    let asked = Asked {
        path,
        name: path.to_str().unwrap(),
        is_dir: false,
        plays,
        at: None,
        line: None,
    };
    answer(asked, documents)
}

const ZIP: &[u8] = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

#[test]
fn a_document_read_outside_shows_its_words_and_is_cut_on_a_letter() {
    let p = file("old.doc", b"\xd0\xcf\x11\xe0\0\0");
    let alone = ask(&p, "", None);
    assert_eq!((alone.head.as_str(), alone.flow), ("", false));
    if office::can_convert() {
        return; // its pages are shown instead
    }
    let short = ask(&p, "", Some(&Says("söz ", 3)));
    assert_eq!((short.shape.as_str(), short.cut), ("text", false));
    assert!(short.flow);
    // Two bytes a letter behind one: the bound falls inside one.
    let long = ask(&p, "", Some(&Says("aşşş", 40_000)));
    assert!(long.cut && long.head.len() <= 128 * 1024 && long.head.len() > 128 * 1024 - 2);
}

#[test]
fn an_archive_opens_as_folders_and_a_package_keeps_its_card() {
    let zip = ask(&file("a.zip", ZIP), "", None);
    assert!(zip.opens && !zip.flow);
    let tar = ask(&file("a.tar.gz", b"\x1f\x8b\x08\0"), "", None);
    assert!(tar.opens && !tar.flow);
    let package = ask(&file("a.pkg.tar.gz", b"\x1f\x8b\x08\0"), "", None);
    assert!(package.opens && package.flow);
}

#[test]
fn a_name_says_what_plays_and_bytes_only_where_nothing_else_shows() {
    let mut broadcast = Vec::new();
    for _ in 0..20 {
        broadcast.extend_from_slice(b"G\x40\0\x10");
        broadcast.extend_from_slice(&[0xff; 184]);
    }
    assert_eq!(ask(&file("a.ts", &broadcast), "", None).media, "video");
    let code = ask(&file("b.ts", b"const a = 1;\n"), "", None);
    assert_eq!((code.shape.as_str(), code.media.as_str()), ("text", ""));
    assert_eq!(ask(&file("c.mp3", b"\0"), "audio", None).media, "audio");
}

#[test]
fn a_page_is_listed_here_or_asked_for_outside() {
    let zip = file("b.zip", ZIP);
    assert!(flow(&zip, true, None).is_ok());
    let pdf = file("a.rtf", b"{\\rtf1 a}");
    assert!(flow(&pdf, false, None).unwrap_err().contains("extractor"));
    assert_eq!(flow(&pdf, false, Some(&Says("no", 1))).unwrap_err(), "no");
}

/// Bytes no name and no reader accounts for.
const UNKNOWN: &[u8] = &[0, 1, 2, 3, 0xff, 0xfe, 0, 9, 8, 7];

#[test]
fn a_file_nothing_shows_is_said_to_be_looked_into() {
    let says = Says("no", 1);
    let reads: Option<&dyn Documents> = Some(&says);
    let unknown = file("a.xyzzy", UNKNOWN);
    assert!(ask(&unknown, "", reads).seen);
    assert!(!ask(&unknown, "", None).seen, "nobody would look");
    assert!(ask(&file("a.exe", b"MZ\0\0\x01\x02\xff"), "", reads).seen);
    // Shown already: words, a sound, an archive's folders, a picture.
    assert!(!ask(&file("a.log", b"words\n"), "", reads).seen);
    assert!(!ask(&file("d.mp3", b"\0"), "audio", reads).seen);
    assert!(!ask(&file("c.zip", ZIP), "", reads).seen);
    assert!(!ask(&file("a.png", b"\x89PNG\r\n\x1a\n"), "", reads).seen);
    // And there is nothing to see in an empty one.
    assert!(!ask(&file("empty.xyzzy", b""), "", reads).seen);
}
