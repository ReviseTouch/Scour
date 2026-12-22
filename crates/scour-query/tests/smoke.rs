//! The query language, from outside.
//!
//! Every example in [`SYNTAX`] is parsed and checked here: that document is
//! served to language models, so an example in it that no longer works teaches
//! the wrong language.

use scour_core::{Ast, Cmp, Kind, Match, TimeField};
use scour_query::{SYNTAX, describe, glob_matches, parse, parse_at};

/// One flattened list of every alternative, for terse assertions.
fn alts(q: &str) -> Vec<(bool, Match)> {
    parse_at(q, NOW)
        .groups
        .into_iter()
        .flat_map(|g| g.alts)
        .collect()
}

/// 2027-01-15T08:00:00Z. Fixed so relative windows are assertable.
const NOW: i64 = 1_800_000_000;

#[test]
fn the_everyday_query() {
    let q = parse_at("rapor ext:pdf dm:30d", NOW);
    assert_eq!(q.groups.len(), 3);
    assert_eq!(q.narrowing_terms(3), vec!["rapor"]);
    assert!(!q.needs_content());
    assert_eq!(
        alts("rapor ext:pdf dm:30d"),
        vec![
            (false, Match::NameContains("rapor".into())),
            (false, Match::Ext(vec!["pdf".into()])),
            (
                false,
                Match::Time(TimeField::Modified, Cmp::Ge, NOW - 30 * 86_400)
            ),
        ]
    );
}

#[test]
fn an_empty_query_is_empty_not_an_error() {
    for input in ["", "   ", "\t\n", "\"\"", "!"] {
        assert!(parse(input).is_empty(), "{input:?} should parse to nothing");
    }
}

#[test]
fn parsing_never_panics_on_partial_input() {
    // Everything-style search parses on every keystroke, so half-typed queries
    // are the common case, not the edge case.
    for input in [
        "size:",
        "size:>",
        "ext:",
        "dm:",
        "dm:>",
        "\"unclosed",
        "a|",
        "|b",
        "|",
        "!!x",
        "::",
        "kind:",
        "path:",
        "*",
        "?",
        "**",
        "a b c d e f g",
        "content:",
    ] {
        let _ = parse_at(input, NOW);
    }
}

#[test]
fn queries_survive_a_json_round_trip() {
    // The wire protocol and the MCP server both carry the parsed tree.
    let q = parse_at(
        "rapor|belge !tmp ext:pdf;docx size:>1mb kind:doc dc:2026-01-31",
        NOW,
    );
    let json = serde_json::to_string(&q).expect("serialise");
    let back: Ast = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(q, back);
}

#[test]
fn glob_agrees_with_what_the_parser_produced() {
    let Some((false, Match::NameGlob(p))) = alts("*.rs").into_iter().next() else {
        panic!("a wildcard term should parse to a glob");
    };
    assert!(glob_matches(&p, "main.rs"));
    assert!(!glob_matches(&p, "main.rst"));
}

#[test]
fn content_terms_are_recognised_and_flagged() {
    let q = parse_at("content:fatura ext:pdf", NOW);
    assert!(
        q.needs_content(),
        "an index must be able to refuse this before searching"
    );
    assert_eq!(
        alts("content:fatura")[0].1,
        Match::ContentContains("fatura".into())
    );
}

#[test]
fn turkish_folding_is_applied_to_every_kind_of_term() {
    assert_eq!(
        alts("İSTANBUL")[0].1,
        Match::NameContains("istanbul".into())
    );
    assert_eq!(alts("ext:JPG")[0].1, Match::Ext(vec!["jpg".into()]));
    assert_eq!(
        alts("path:BELGELER")[0].1,
        Match::PathContains("belgeler".into())
    );
    assert_eq!(alts("kind:KLASÖR")[0].1, Match::Kind(vec![Kind::Dir]));
}

#[test]
fn describe_reads_back_what_was_asked() {
    assert_eq!(describe(&parse("")), "everything");
    assert_eq!(
        describe(&parse_at("rapor ext:pdf", NOW)),
        "name contains \"rapor\" and extension is .pdf"
    );
    assert_eq!(
        describe(&parse_at("a|!b", NOW)),
        "(name contains \"a\" or not name contains \"b\")"
    );
}

/// Every fenced example and table row in [`SYNTAX`] must parse to something
/// other than a literal string, the parser's fallback for what it cannot read.
#[test]
fn every_documented_example_still_works() {
    let examples = [
        "rapor ext:pdf dm:30d",
        "*.log size:>100mb",
        "folder: node_modules",
        "path:src ext:rs !test",
        "kind:image dm:today",
        "\"annual report\" ext:docx;pdf",
    ];
    for e in examples {
        assert!(SYNTAX.contains(e), "example {e:?} is missing from SYNTAX");
        let q = parse_at(e, NOW);
        assert!(!q.is_empty(), "documented example {e:?} parsed to nothing");
    }

    // The field table, checked term by term against what it promises.
    let claims: &[(&str, Match)] = &[
        ("ext:rs", Match::Ext(vec!["rs".into()])),
        (
            "ext:rs;toml;md",
            Match::Ext(vec!["rs".into(), "toml".into(), "md".into()]),
        ),
        ("path:src/api", Match::PathContains("src/api".into())),
        ("file:", Match::IsDir(false)),
        ("folder:", Match::IsDir(true)),
        ("size:>1mb", Match::Size(Cmp::Gt, 1_048_576)),
        ("kind:code", Match::Kind(vec![Kind::Code])),
        (
            "dm:7d",
            Match::Time(TimeField::Modified, Cmp::Ge, NOW - 7 * 86_400),
        ),
        (
            "dc:2026-01-31",
            Match::Time(TimeField::Created, Cmp::Eq, 1_769_817_600),
        ),
        (
            "da:>2026-01-01",
            Match::Time(TimeField::Accessed, Cmp::Gt, 1_767_225_600 + 86_399),
        ),
        ("content:invoice", Match::ContentContains("invoice".into())),
        (
            "content:~invoice",
            Match::ContentContains("~invoice".into()),
        ),
        ("zip:", Match::InZip { only: true }),
        ("inzip:", Match::InZip { only: true }),
        ("withzip:", Match::InZip { only: false }),
    ];
    for (input, expected) in claims {
        assert!(SYNTAX.contains(input), "{input:?} is documented nowhere");
        assert_eq!(
            &alts(input)[0].1,
            expected,
            "SYNTAX claims something {input:?} does not do"
        );
    }

    // Every size unit the document lists.
    for (unit, mult) in [
        ("b", 1_i64),
        ("kb", 1024),
        ("mb", 1024 * 1024),
        ("gb", 1024_i64.pow(3)),
        ("tb", 1024_i64.pow(4)),
    ] {
        assert_eq!(
            alts(&format!("size:>2{unit}"))[0].1,
            Match::Size(Cmp::Gt, 2 * mult)
        );
    }

    // Every relative window it lists.
    for (word, days) in [
        ("today", 1_i64),
        ("yesterday", 2),
        ("week", 7),
        ("month", 30),
        ("year", 365),
    ] {
        assert_eq!(
            alts(&format!("dm:{word}"))[0].1,
            Match::Time(TimeField::Modified, Cmp::Ge, NOW - days * 86_400),
            "SYNTAX documents dm:{word}"
        );
    }
    for (spec, secs) in [
        ("24h", 24 * 3600_i64),
        ("7d", 7 * 86_400),
        ("2w", 14 * 86_400),
        ("6m", 180 * 86_400),
        ("1y", 365 * 86_400),
    ] {
        assert_eq!(
            alts(&format!("dm:{spec}"))[0].1,
            Match::Time(TimeField::Modified, Cmp::Ge, NOW - secs),
            "SYNTAX documents dm:{spec}"
        );
    }

    // Every kind name it lists.
    for name in [
        "file",
        "folder",
        "code",
        "image",
        "archive",
        "package",
        "extractable",
        "doc",
        "exec",
        "media",
    ] {
        assert!(
            matches!(alts(&format!("kind:{name}"))[0].1, Match::Kind(_)),
            "SYNTAX lists kind:{name} but the parser does not know it"
        );
    }

    // And the two claims about how forgiving it is.
    assert_eq!(
        alts("size:abc")[0].1,
        Match::NameContains("size:abc".into())
    );
    // Text rather than a field, still — and about the path, because it has a
    // separator in it. Which is what `C:/Users` is.
    assert_eq!(
        alts("C:/Users")[0].1,
        Match::PathContains("c:/users".into())
    );
    assert_eq!(
        alts("http://example")[0].1,
        Match::PathContains("http://example".into())
    );
}

#[test]
fn a_comparison_on_a_relative_window_is_not_dropped() {
    // `dm:<7d` is "not touched in a week", the opposite of `dm:>7d`.
    let now = 1_785_000_000;
    let week = 7 * 86_400;
    let of = |q: &str| match &parse_at(q, now).groups[..] {
        [g] => match &g.alts[..] {
            [(false, Match::Time(f, cmp, at))] => (*f, *cmp, *at),
            other => panic!("{q}: {other:?}"),
        },
        other => panic!("{q}: {other:?}"),
    };
    assert_eq!(of("dm:7d"), (TimeField::Modified, Cmp::Ge, now - week));
    assert_eq!(of("dm:>7d"), (TimeField::Modified, Cmp::Gt, now - week));
    assert_eq!(of("dm:<7d"), (TimeField::Modified, Cmp::Lt, now - week));
    assert_eq!(of("da:<24h"), (TimeField::Accessed, Cmp::Lt, now - 86_400));
}

/// Does `q` hold at instant `t`? Equality on a time is its whole UTC day, as
/// every index evaluates it.
fn holds_at(q: &str, t: i64) -> bool {
    parse_at(q, NOW).groups.iter().all(|g| {
        g.alts.iter().any(|(neg, m)| {
            let hit = match m {
                Match::Time(_, Cmp::Eq, at) => t >= *at && t < at + 86_400,
                Match::Time(_, cmp, at) => cmp.holds(t, *at),
                other => panic!("{q}: {other:?}"),
            };
            hit != *neg
        })
    })
}

#[test]
fn a_calendar_date_as_a_bound_holds_the_whole_day() {
    // 2026-11-24T00:00:00Z, and the seconds either side of that day's edges.
    let day = 1_795_478_400;
    let probes = [
        day - 86_400,
        day - 1,
        day,
        day + 43_200,
        day + 86_399,
        day + 86_400,
        day + 2 * 86_400,
    ];
    let days = |q: &str| probes.map(|t| holds_at(q, t));
    for f in ["dm", "dc", "da"] {
        let on = days(&format!("{f}:2026-11-24"));
        assert_eq!(on, [false, false, true, true, true, false, false]);
        assert_eq!(days(&format!("{f}:2026-11-24..2026-11-24")), on);
        assert_eq!(
            days(&format!("{f}:2026-11-23..2026-11-24")),
            [true, true, true, true, true, false, false]
        );
        assert_eq!(
            days(&format!("{f}:<=2026-11-24")),
            [true, true, true, true, true, false, false]
        );
        assert_eq!(
            days(&format!("{f}:..2026-11-24")),
            days(&format!("{f}:<=2026-11-24"))
        );
        assert_eq!(
            days(&format!("{f}:>2026-11-24")),
            [false, false, false, false, false, true, true]
        );
        assert_eq!(
            days(&format!("{f}:<2026-11-24")),
            [true, true, false, false, false, false, false]
        );
        assert_eq!(
            days(&format!("{f}:>=2026-11-24")),
            [false, false, true, true, true, true, true]
        );
        assert_eq!(
            days(&format!("{f}:2026-11-24..")),
            days(&format!("{f}:>=2026-11-24"))
        );
    }
    // Read back as typed, so the sentence can be pasted in again.
    assert_eq!(
        describe(&parse_at("dm:2026-11-24..2026-11-24", NOW)),
        "modified >= 2026-11-24 and modified <= 2026-11-24"
    );
    assert_eq!(
        describe(&parse_at("dm:>2026-11-24", NOW)),
        "modified > 2026-11-24"
    );
}

/// A shorthand of several parts is negated as a whole: one group, each part
/// negated, so it holds exactly where the shorthand does not.
#[test]
fn a_negated_shorthand_is_negated_as_a_whole() {
    let groups = |q: &str| -> Vec<Vec<(bool, Match)>> {
        parse_at(q, NOW)
            .groups
            .into_iter()
            .map(|g| g.alts)
            .collect()
    };
    let nov1 = 1_793_491_200;
    let nov24 = 1_795_478_400;
    let m = TimeField::Modified;
    assert_eq!(
        groups("!dm:2026-11-01..2026-11-24"),
        vec![vec![
            (true, Match::Time(m, Cmp::Ge, nov1)),
            (true, Match::Time(m, Cmp::Le, nov24 + 86_399)),
        ]]
    );
    // A bare day is one term already: equality is the whole day.
    assert_eq!(
        groups("!dm:2026-11-24"),
        vec![vec![(true, Match::Time(m, Cmp::Eq, nov24))]]
    );
    assert_eq!(
        groups("!size:1mb..2mb"),
        vec![vec![
            (true, Match::Size(Cmp::Ge, 1_048_576)),
            (true, Match::Size(Cmp::Le, 2_097_152)),
        ]]
    );
    assert_eq!(
        groups("!empty:"),
        vec![vec![
            (true, Match::IsDir(false)),
            (true, Match::Size(Cmp::Eq, 0)),
        ]]
    );
    // Un-negated, each part is its own term, as before.
    assert_eq!(groups("empty:").len(), 2);
    assert_eq!(groups("size:1mb..2mb").len(), 2);
    // Open at one end there is one part.
    assert_eq!(
        groups("!size:1mb.."),
        vec![vec![(true, Match::Size(Cmp::Ge, 1_048_576))]]
    );

    // At every probe, the negation holds exactly where the range does not.
    let probes = [nov1 - 1, nov1, nov24, nov24 + 86_399, nov24 + 86_400];
    for q in ["dm:2026-11-01..2026-11-24", "dm:2026-11-24", "dm:30d..7d"] {
        for t in probes {
            assert_ne!(holds_at(q, t), holds_at(&format!("!{q}"), t), "{q} at {t}");
        }
    }

    // What `explain` reads back, and that the reading parses to the same tree.
    assert_eq!(
        describe(&parse_at("!dm:2026-11-01..2026-11-24", NOW)),
        "(not modified >= 2026-11-01 or not modified <= 2026-11-24)"
    );
    assert_eq!(
        describe(&parse_at("!empty:", NOW)),
        "(not is a file or not size = 0 B)"
    );
    for (short, long) in [
        (
            "!dm:2026-11-01..2026-11-24",
            "!dm:>=2026-11-01|!dm:<=2026-11-24",
        ),
        ("!size:1mb..2mb", "!size:>=1mb|!size:<=2mb"),
        ("!empty:", "!file:|!size:=0"),
    ] {
        assert_eq!(parse_at(short, NOW), parse_at(long, NOW), "{short}");
    }
    assert_eq!(
        scour_query::forgiving("rapport !size:1mb..2mb").as_deref(),
        Some("fuzzy:rapport !size:>=1mb|!size:<=2mb")
    );
}

/// `v:` is `kind:video` and `!d:` is `!kind:doc`; a letter with something
/// after its colon is not one, so `d:\x` and `v:x` read as they always did.
#[test]
fn a_type_is_a_letter_and_a_colon() {
    for (short, long) in [
        ("v:", "kind:video"),
        ("i:", "kind:image"),
        ("İ:", "kind:image"),
        ("I:", "kind:image"),
        ("D:", "kind:doc"),
        ("z:", "kind:archive"),
        ("s:", "kind:audio"),
        ("a:", "app:"),
        ("!A:", "!app:"),
        ("app:krita", "app: krita"),
        ("a: krita", "app: krita"),
        ("a:krita", "app:krita"),
        ("A:krita", "app: krita"),
        ("!a:krita", "!app:krita"),
        ("e:", "kind:exec"),
        ("rapor !d:", "rapor !kind:doc"),
        ("v:|i:", "kind:video|kind:image"),
    ] {
        assert_eq!(parse_at(short, NOW), parse_at(long, NOW), "{short}");
    }
    for q in ["d:\\x", "v:x", "q:", "vv:", "\"v:\""] {
        let kinds = parse_at(q, NOW)
            .groups
            .iter()
            .flat_map(|g| &g.alts)
            .any(|(_, m)| matches!(m, Match::Kind(_)));
        assert!(!kinds, "{q}");
    }
    assert_eq!(
        describe(&parse_at("v:", NOW)),
        describe(&parse_at("kind:video", NOW))
    );
    // A drive's path is not the applications.
    assert_ne!(parse_at("a:\\x", NOW), parse_at("app:\\x", NOW));
    assert_ne!(parse_at("a:/x", NOW), parse_at("app:/x", NOW));
}

#[test]
fn a_relative_bound_keeps_its_exact_instant() {
    let week = 7 * 86_400;
    let month = 30 * 86_400;
    let of = |q: &str| -> Vec<(Cmp, i64)> {
        alts(q)
            .into_iter()
            .map(|(_, m)| match m {
                Match::Time(_, cmp, at) => (cmp, at),
                other => panic!("{q}: {other:?}"),
            })
            .collect()
    };
    assert_eq!(of("dm:<=7d"), vec![(Cmp::Le, NOW - week)]);
    assert_eq!(of("dm:>7d"), vec![(Cmp::Gt, NOW - week)]);
    assert_eq!(
        of("dm:30d..7d"),
        vec![(Cmp::Ge, NOW - month), (Cmp::Le, NOW - week)]
    );
}

#[test]
fn operators_survive_the_spaces_around_them() {
    // Whitespace splitting runs first, so `a | b` reaches the parser as three
    // tokens and `! main` as two.
    let now = 1_785_000_000;
    let shape = |q: &str| {
        parse_at(q, now)
            .groups
            .iter()
            .map(|g| g.alts.len())
            .collect::<Vec<_>>()
    };
    for q in ["a|b", "a | b", "a |b", "a| b"] {
        assert_eq!(shape(q), vec![2], "{q:?} should be one group of two");
    }
    for q in ["!main", "! main"] {
        let ast = parse_at(q, now);
        assert_eq!(ast.groups.len(), 1, "{q:?}");
        assert!(ast.groups[0].alts[0].0, "{q:?} should be negated");
    }
    // And a bang that is part of a word stays part of the word.
    let ast = parse_at("hello! doc", now);
    assert_eq!(ast.groups.len(), 2);
    assert!(
        !ast.groups[0].alts[0].0,
        "`hello!` is a name, not a negation"
    );
    assert!(!ast.groups[1].alts[0].0);
}

#[test]
fn zip_and_inzip_terms_parse_in_english_and_turkish() {
    assert_eq!(alts("zip:"), vec![(false, Match::InZip { only: true })]);
    assert_eq!(
        alts("arşivde: fatura"),
        vec![
            (false, Match::InZip { only: true }),
            (false, Match::NameContains("fatura".into())),
        ]
    );
    assert_eq!(alts("zip:fatura"), alts("zip: fatura"));
    assert_eq!(alts("inzip:"), vec![(false, Match::InZip { only: true })]);
    assert_eq!(
        alts("zipte:rapor"),
        vec![
            (false, Match::InZip { only: true }),
            (false, Match::NameContains("rapor".into())),
        ]
    );
    assert_eq!(
        alts("withzip:fatura"),
        vec![
            (false, Match::InZip { only: false }),
            (false, Match::NameContains("fatura".into())),
        ]
    );
    assert_eq!(alts("arşivdahil:fatura"), alts("withzip: fatura"));
    assert_eq!(
        alts("archive:"),
        vec![(false, Match::Kind(vec![Kind::Archive]))]
    );
    assert_eq!(
        alts("paket:"),
        vec![(false, Match::Kind(vec![Kind::Package]))]
    );
}
