//! Every word of Scour's own a reader writes into a drawing is in the shipped
//! catalogue: one that is not would stand in English in a Turkish preview.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The calls whose words are Scour's, and whether only the first is: a fact's
/// value is the file's own unless it is `said`.
const SAYS: &[(&str, bool)] = &[
    ("said(", false),
    (".put(", true),
    (".first(", true),
    (".part(", false),
    (" names(", false),
    (" count(", false),
    ("listed(", false),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

/// The string literals in a call's arguments, `code` starting inside its
/// parenthesis; a pattern matched on, before `=>`, is no word.
fn literals(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 1;
    let mut rest = code;
    while depth > 0 {
        let Some(at) = rest.find(['(', ')', '"', '\'']) else {
            break;
        };
        let c = rest.as_bytes()[at];
        rest = &rest[at + 1..];
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            // A character, so that `'"'` opens nothing.
            b'\'' => {
                if let Some(end) = rest.char_indices().nth(1).filter(|(_, c)| *c == '\'') {
                    rest = &rest[end.0 + 1..];
                }
            }
            _ => {
                let mut end = 0;
                while rest.as_bytes()[end] != b'"' {
                    end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
                }
                let word = rest[..end].to_owned();
                rest = &rest[end + 1..];
                let next = rest.trim_start();
                if !next.starts_with("=>") && !next.starts_with('|') {
                    out.push(word);
                }
            }
        }
    }
    out
}

#[test]
fn every_word_a_reader_says_is_translated() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let catalogue =
        std::fs::read_to_string(here.join("../../../lang/tr/LC_MESSAGES/scour.po")).unwrap();
    let mut files = Vec::new();
    sources(&here.join("src"), &mut files);
    let mut missing = BTreeSet::new();
    let mut found = 0;
    for path in files {
        let code = std::fs::read_to_string(&path).unwrap();
        let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
        for (call, first) in SAYS {
            for (at, _) in code.match_indices(call) {
                let before = code[..at].trim_end();
                if before.ends_with("fn") || before.ends_with("//") {
                    continue;
                }
                let words = literals(&code[at + call.len()..]);
                for word in words.into_iter().take(if *first { 1 } else { usize::MAX }) {
                    found += 1;
                    if word.chars().any(char::is_alphabetic)
                        && !catalogue.contains(&format!("msgid \"{word}\"\n"))
                    {
                        missing.insert(word);
                    }
                }
            }
        }
    }
    assert!(found > 100, "only {found} words found: is a call renamed?");
    // How the language parts a number's thousands.
    let parted = format!("msgid \"{}\"\n", scour_flow::THOUSAND);
    assert!(catalogue.contains(&parted));
    let list: Vec<String> = missing.into_iter().collect();
    assert!(
        list.is_empty(),
        "not in the catalogue:\n{}",
        list.join("\n")
    );
}
