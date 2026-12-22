//! Compound files written by hand, one of each kind.

#[path = "../../../scour-extract/src/compound/made.rs"]
mod made;

use super::installer::tests::packed;
use super::*;
use made::{compound, summary};

fn shown(b: &[u8]) -> String {
    flow(&Ends::whole(b)).unwrap().unwrap().bounded().text()
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A text as a property holds it.
fn text(s: &str) -> Vec<u8> {
    let mut out = (s.len() as u32 + 1).to_le_bytes().to_vec();
    out.extend(s.as_bytes());
    out.push(0);
    out
}

#[test]
fn any_other_says_its_title_and_shows_its_words() {
    let title = summary(2, 30, &text("Quarterly plan"));
    let b = compound(&[
        ("\u{5}SummaryInformation", &title),
        ("Body", &wide("Words kept in a stream")),
    ]);
    let t = shown(&b);
    assert!(t.starts_with("Quarterly plan\nCompound file"), "{t}");
    assert!(
        t.contains("Text in it") && t.contains("Words kept in a stream"),
        "{t}"
    );
}

#[test]
fn a_publication_gives_the_words_of_its_text_alone() {
    let b = compound(&[
        ("Quill", b""),
        ("CONTENTS", &wide("Davetiye\rCumartesi akşamı bekleriz\r")),
        ("Contents", &wide("Inner names nobody wrote")),
    ]);
    let t = shown(&b);
    assert!(t.contains("Davetiye\nCumartesi akşamı bekleriz"), "{t}");
    assert!(!t.contains("nobody wrote"), "{t}");
}

#[test]
fn the_program_that_wrote_it_is_named_by_its_type_too() {
    let mut kind = vec![0u8; 28];
    kind.extend(text("Microsoft Publisher 3.0"));
    let t = shown(&compound(&[("\u{1}CompObj", &kind)]));
    assert!(t.contains("Made with\nMicrosoft Publisher 3.0\n"), "{t}");
}

#[test]
fn a_hangul_document_is_its_paragraphs() {
    let mut head = b"HWP Document File".to_vec();
    head.resize(40, 0);
    let mut section = Vec::new();
    let mut record = |kind: u32, data: &[u8]| {
        section.extend((kind | (data.len() as u32) << 20).to_le_bytes());
        section.extend(data);
    };
    record(66, b"look");
    // A mark eight units long before the words, and the paragraph's end.
    let mark = [&[2u16; 1][..], &[0x6162; 6], &[2]].concat();
    let mark: Vec<u8> = mark.into_iter().flat_map(u16::to_le_bytes).collect();
    record(67, &[&mark[..], &wide("안녕하세요 세계\r")].concat());
    record(67, &wide("Second paragraph\r"));
    let b = compound(&[("FileHeader", &head), ("Section0", &section)]);
    let t = shown(&b);
    assert!(t.contains("Hangul document"), "{t}");
    assert!(t.contains("안녕하세요 세계\nSecond paragraph"), "{t}");
}

#[test]
fn an_installer_says_its_product_and_lists_its_files() {
    // The pool: each text's length and uses, the page before them.
    let texts = [
        "ProductName",
        "Scour Örnek",
        "ProductVersion",
        "1.2.3",
        "Manufacturer",
        "Biri",
        "File",
        "FileName",
        "FileSize",
        "Version",
        "f1",
        "SHORT~1.EXE|a long name.exe",
        "2.0",
    ];
    let mut pool = vec![0xe9, 0xfd, 0, 0];
    let mut data = Vec::new();
    for t in texts {
        pool.extend((t.len() as u16).to_le_bytes());
        pool.extend(1u16.to_le_bytes());
        data.extend(t.as_bytes());
    }
    let n = |t: &str| texts.iter().position(|x| *x == t).unwrap() as u16 + 1;
    let column =
        |cells: &[u16]| -> Vec<u8> { cells.iter().flat_map(|c| c.to_le_bytes()).collect() };
    let property = [
        column(&[n("ProductName"), n("ProductVersion"), n("Manufacturer")]),
        column(&[n("Scour Örnek"), n("1.2.3"), n("Biri")]),
    ]
    .concat();
    // File's four columns: its key, its name, its size, its version.
    let columns = [
        column(&[n("File"); 4]),
        column(&[0x8001, 0x8002, 0x8003, 0x8004]),
        column(&[n("File"), n("FileName"), n("FileSize"), n("Version")]),
        column(&[
            0x8000 | 0x2d48,
            0x8000 | 0x0fff,
            0x8000 | 0x0104,
            0x8000 | 0x1d48,
        ]),
    ]
    .concat();
    let mut file = column(&[n("f1"), n("SHORT~1.EXE|a long name.exe")]);
    file.extend((0x8000_0000u32 + 2048).to_le_bytes());
    file.extend(column(&[n("2.0")]));
    let names: Vec<String> = ["_StringPool", "_StringData", "Property", "_Columns", "File"]
        .iter()
        .map(|t| packed(t, true))
        .collect();
    let b = compound(&[
        (&names[0], &pool),
        (&names[1], &data),
        (&names[2], &property),
        (&names[3], &columns),
        (&names[4], &file),
        (
            "\u{5}SummaryInformation",
            &summary(7, 30, &text("x64;1055")),
        ),
    ]);
    let t = shown(&b);
    assert!(
        t.starts_with("Scour Örnek\nWindows installer\nVersion\n1.2.3\nMade by\nBiri\n"),
        "{t}"
    );
    assert!(t.contains("64-bit Intel and AMD (x86-64)"), "{t}");
    assert!(
        t.contains("Files it installs\nName\nSize\nVersion\na long name.exe\n2 KB\n2.0"),
        "{t}"
    );
}
