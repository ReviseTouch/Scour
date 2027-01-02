//! Regular expressions over real files: a line at a time, whatever the
//! text's encoding and wherever a read divides it.

use scour_grep::{Budget, Hit, Needle, Options, Outcome};

mod support;
use support::*;

fn hits(pattern: &str, name: &str, bytes: &[u8]) -> Vec<Hit> {
    let dir = tempfile::tempdir().unwrap();
    let files = [put(dir.path(), name, bytes)];
    let scanner = scanner(
        Needle::Regex(pattern.into()),
        Options::default(),
        dir.path(),
    );
    match scanner.scan(&files, &Budget::unlimited()).remove(0) {
        Outcome::Found { hits, .. } => hits,
        Outcome::Clean => Vec::new(),
        other => panic!("{pattern}: {other:?}"),
    }
}

#[test]
fn a_windows_line_ends_where_it_is_seen_to() {
    let found = hits("foo$", "a.txt", b"bir foo\r\niki\r\n");
    assert_eq!(
        (found[0].line, found[0].text.as_str()),
        (Some(1), "bir foo")
    );
}

#[test]
fn marked_text_is_read_past_its_mark() {
    assert_eq!(hits("^foo", "a.txt", b"\xEF\xBB\xBFfoo ilk\n").len(), 1);
    let mut wide = vec![0xFF, 0xFE];
    wide.extend(utf16le("bir şehir12 son\r\n"));
    let found = hits(r"şehir\d+", "b.txt", &wide);
    let (at, len) = found[0].at;
    assert_eq!(&found[0].text[at as usize..(at + len) as usize], "şehir12");
}

#[test]
fn a_find_stays_on_one_line() {
    assert!(hits(r"foo\s+bar", "a.txt", b"foo\nbar\n").is_empty());
}

/// `^` is a line's beginning, not the beginning of what one read held.
#[test]
fn where_a_read_divides_a_file_is_not_a_line() {
    let line = "aaaaaaa bbbbbbb ccccccc\r\n";
    let long = line.repeat(100_000);
    assert!(hits("^[bc]|^ ", "a.txt", long.as_bytes()).is_empty());
    let mut wide = vec![0xFF, 0xFE];
    wide.extend(utf16le(&long));
    assert!(hits("^[bc]|^ |[ab]$", "b.txt", &wide).is_empty());
    let zip = make_zip(&[
        ("word/document.txt", 8, long.as_bytes()),
        ("b.txt", 8, &wide),
    ]);
    assert!(hits("^[bc]|^ |[ab]$", "c.zip", &zip).is_empty());
}
