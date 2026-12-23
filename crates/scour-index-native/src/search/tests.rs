use super::*;
use crate::columns::BLOCK;
use crate::names::{Folded, NameArena, NameWriter};
use scour_core::text::{Folder, Unaccented};
use scour_core::{Entry, EntryId, Meta, SourceId};

#[test]
fn a_needle_finds_what_a_plain_lowercase_contains_would() {
    let mut fold = Folded::new();
    for (name, needle) in [
        ("main.rs", "main"),
        ("MAIN.RS", "main"),
        ("Rapor-2026.pdf", "rapor"),
        ("rapor", "rapor"),
        ("a", "ab"),
        ("abc", "bc"),
        ("abc", "d"),
        ("", "x"),
        ("READ[ME]", "d[m"),
        ("READ{ME}", "d[m"),
    ] {
        let n = Needle::new(needle);
        let want = name.to_ascii_lowercase().contains(needle);
        assert_eq!(
            n.found_in(fold.fold_bytes(name.as_bytes())),
            want,
            "{name:?} contains {needle:?}"
        );
    }
}

#[test]
fn a_non_ascii_name_still_goes_through_the_real_folding() {
    let mut fold = Folded::new();
    // The Turkish rule: the query is folded by the parser, the name here.
    let folded =
        |fold: &mut Folded, text: &str| -> Vec<u8> { fold.fold_bytes(text.as_bytes()).to_vec() };
    assert!(Needle::new("istanbul").found_in(&folded(&mut fold, "İSTANBUL.txt")));
    assert!(Needle::new("isparta").found_in(&folded(&mut fold, "ısparta.md")));
    assert!(Needle::new("ogut").found_in(&folded(&mut fold, "Öğüt.docx")));
    assert!(Needle::new("strasse").found_in(&folded(&mut fold, "Straße 12.pdf")));
    assert!(!Needle::new("zzz").found_in(&folded(&mut fold, "Öğüt.docx")));
}

#[test]
fn the_folded_extension_is_the_one_the_core_defines() {
    for name in [
        "main.rs",
        "a.tar.gz",
        ".bashrc",
        "noext",
        "trailing.",
        "x.averyverylongextension",
        "UPPER.PDF",
        "İstanbul.TXT",
        "Résumé.PDÉ",
    ] {
        let folded = Unaccented.fold(name);
        let want = scour_core::ext_of(name);
        assert_eq!(
            crate::extension_order::folded_extension(name.as_bytes(), folded.as_bytes()),
            want.as_bytes(),
            "{name:?}"
        );
    }
}

/// Names of few letters, so that terms are met often, mid-name and at a
/// name's end; a quarter of the rows are named at length.
fn names(rows: usize, longest: usize) -> Vec<String> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let letters = ["a", "b", "ab", ".", "c", "ñ", "ß", "-", "x.rs", "İ", "B"];
    (0..rows)
        .map(|_| {
            let most = if next(4) == 0 { longest } else { 14 };
            let long = 1 + next(most);
            let mut name = String::new();
            while name.len() < long {
                name.push_str(letters[next(letters.len())]);
            }
            name
        })
        .collect()
}

/// A block's names searched at once hold what each of them holds alone: over
/// names that cross the sixty-four bytes a mask covers, a last block that is
/// not full, and blocks too long to be masked.
#[test]
fn a_block_of_names_is_searched_as_its_names_are() {
    for longest in [14, 90, 200, 1_000, 4_000] {
        let mut long = 0;
        let names = names(10 * BLOCK + 7, longest);
        let mut writer = NameWriter::new();
        names.iter().for_each(|name| writer.push(name));
        let blob = writer.finish_folded();
        let arena = NameArena::open(&blob).expect("arena");
        let mut cut = Cut::new(arena);
        for block in (0..11).chain([3, 0, 11, 10]) {
            cut.turn_to(block);
            long += u32::from(cut.is_long());
            let row = |i: usize| arena.get(block * BLOCK + i);
            for term in [
                "", "a", "b", ".", "z", "ab", "ba", "aa", "a.", "zz", "aba", "x.rs", "bab", "n",
                "ss", "abab-", "cab.c", "\0", "b\0", "\0a",
            ] {
                let has = cut.holding(&Needle::new(term));
                let ends = cut.holding(Ending::new(term).closed());
                for i in 0..BLOCK {
                    let Some(name) = row(i) else {
                        continue;
                    };
                    let (has, ends) = (has >> i & 1 != 0, ends >> i & 1 != 0);
                    assert_eq!(has, name.contains(term), "{name:?} has {term:?}");
                    assert_eq!(ends, name.ends_with(term), "{name:?} ends in {term:?}");
                }
            }
            for i in 0..BLOCK {
                assert_eq!(cut.name(i), row(i).unwrap_or_default().as_bytes());
            }
        }
        assert_eq!(long > 0, longest == 4_000, "{long} long blocks");
    }
}

/// The two ways of asking what matches say the same of every row, also where a
/// block is too long to be masked.
#[test]
fn a_block_is_sieved_as_its_rows_are_accepted() {
    sieve_as_accepted(90);
    sieve_as_accepted(4_000);
}

fn sieve_as_accepted(longest: usize) {
    const NOW: i64 = 1_785_000_000;
    let entries: Vec<Entry> = names(20 * BLOCK + 9, longest)
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let path = format!("/h/d{}/ab{}/{i}{name}", i % 7, i % 3);
            Entry {
                id: EntryId::path_hash(SourceId((i % 2) as u32), &path),
                path,
                is_dir: i % 11 == 0,
                meta: Meta {
                    mtime: NOW - (i as i64 * 7_919) % 9_000_000,
                    size: (i as i64 % 13).min(1) * ((i as i64 * 104_729) % 3_000_000),
                    mode: 0o600 + (i as i64 % 8),
                    ..Meta::UNKNOWN
                },
            }
        })
        .collect();
    let mut live = crate::Live::from_bytes(1, 0, crate::build(&entries)).expect("live");
    (0..entries.len()).step_by(5).for_each(|row| {
        live.kill(row);
    });
    let seg = live.view().expect("view");
    let mut silent = Vec::new();
    for query in [
        "",
        "a",
        "ab",
        "aba",
        "!ab",
        "a b",
        "ab|x.rs",
        "!a !b",
        "\"ñ\"",
        "ñb|ñ.",
        "!ñ a",
        "case:B",
        "case:b",
        "case:aB|case:İ",
        "!case:B b",
        "ext:rs",
        "!ext:rs",
        "ext:rs;b",
        "*.rs",
        "1*x.rs",
        "1*",
        "?2*b*",
        "????",
        "*ñ*b",
        "!*a*b*",
        "kind:code",
        "folder:",
        "file: a",
        "size:>1mb",
        "!size:>1mb",
        "size:1kb..1mb",
        "empty:",
        "dm:30d",
        "!dm:30d..7d",
        "under:/h/d3",
        "!under:/h/d3 a",
        "parent:/h/d1/ab1",
        "path:ab2",
        "path:d3/ab",
        "path:ab1/7",
        "size:>2mb|ext:rs",
        "path:ab1/7|path:ñ",
        "depth:>3",
        "!depth:=3 a",
        "len:>40",
        "len:<=6|len:=9",
        "mine: a",
        "!mine:|b",
        "fuzzy:abcab",
        "!fuzzy:x.rsa b",
        "letters:abc",
        "~abab",
        "regex:^1.*b$",
        "regex:ñ|!regex:b",
        "x.rs\0|bab",
    ] {
        let plan = Plan::compile(&scour_query::parse_at(query, NOW), &seg).expect("plan");
        let mut sieve = Sieve::new(&seg, &plan);
        let mut matched = 0;
        for block in 0..seg.rows().div_ceil(BLOCK) {
            let found = sieve.matching(block);
            for row in (block * BLOCK..seg.rows()).take(BLOCK) {
                let name = seg.folded.get(row).unwrap_or_default().as_bytes();
                let want = seg.is_alive(row) && plan.accepts(&seg, row, name);
                assert_eq!(
                    found >> (row % BLOCK) & 1 != 0,
                    want,
                    "{query:?}, row {row}"
                );
                matched += usize::from(want);
            }
        }
        if matched == 0 {
            silent.push(query);
        }
    }
    assert_eq!(silent, ["~abab"], "the others are meant to match");
}
