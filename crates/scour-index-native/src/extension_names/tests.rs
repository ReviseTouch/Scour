use super::*;
use crate::Live;
use crate::extension_order;

/// Rows of names that end in anything: an extension, capitals, one that folds
/// longer, one too long to be one, none, and only a dot.
fn segment(rows: usize) -> Live {
    let ends = [
        ".rs",
        "",
        ".TXT",
        ".ığ",
        ".Ⱥ",
        ".thirteenchars",
        ".",
        ".7z",
        ".tar.gz",
    ];
    let entries: Vec<scour_core::Entry> = (0..rows)
        .map(|i| {
            let end = match i % 11 {
                9 => format!(".r{}", i % 97),
                10 => format!(".{}", "x".repeat(i % 15)),
                n => ends[n].to_owned(),
            };
            let path = format!("/w/{}{i}{end}", if i % 5 == 0 { "." } else { "" });
            scour_core::Entry {
                id: scour_core::EntryId::path_hash(scour_core::SourceId(0), &path),
                path,
                is_dir: false,
                meta: scour_core::Meta {
                    mtime: (i * 7 % 1_000) as i64,
                    ..scour_core::Meta::UNKNOWN
                },
            }
        })
        .collect();
    Live::from_bytes(1, 0, crate::build::build(&entries)).expect("segment")
}

#[test]
fn every_position_is_named_as_its_row_is_spelled() {
    for rows in [1, 2, 31, 32, 33, 5_000] {
        let live = segment(rows);
        let seg = live.view().expect("view");
        let order = seg.eorder.expect("order");
        let names = live.extension_names(&seg, &order);
        assert!(names.starts.is_sorted(), "{rows} rows");
        for at in 0..rows {
            let row = order.at(at).expect("row") as usize;
            let spelled = seg.names.get(row).expect("name");
            let folded = seg.folded.get(row).expect("fold");
            let want = extension_order::folded_extension(spelled.as_bytes(), folded.as_bytes());
            assert_eq!(names.at(at as u32).as_bytes(), want, "{spelled} at {at}");
        }
    }
}

#[test]
fn a_segment_of_nothing_has_no_names() {
    let live = segment(0);
    let seg = live.view().expect("view");
    let names = ExtensionNames::read(&seg, &seg.eorder.expect("order"));
    assert_eq!(names.at(0), "");
}
