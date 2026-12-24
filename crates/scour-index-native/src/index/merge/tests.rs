use super::*;
use crate::SegmentBytes;
use crate::segment::Live;
use scour_core::{Entry, EntryId, Meta, SourceId};

/// Three segments with dates in common, two sources, dead rows and names of
/// every spelling: folded into one, every file is what the entries left in
/// them would have been built into.
#[test]
fn a_fold_builds_what_the_rows_themselves_would_have() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % below
    };
    let names = [
        "rapor.PDF",
        "İzin.txt",
        "a",
        "a-b",
        "a.b",
        "ağaç.rs",
        "Makefile",
        "x.o",
    ];
    let mut lives = Vec::new();
    let mut left: Vec<Entry> = Vec::new();
    for (number, rows) in [(1u64, 900), (2, 70), (3, 33)] {
        let mut entries: Vec<Entry> = (0..rows)
            .map(|i| {
                let dir = ["/a", "/a-b", "/a/a", "/a.b/c", "", "/a/x/y"][next(6)];
                let path = format!("{dir}/{}{number}{i}", names[next(names.len())]);
                let is_dir = next(9) == 0;
                Entry {
                    id: EntryId::path_hash(SourceId(next(2) as u32), &path),
                    path,
                    is_dir,
                    meta: Meta {
                        mtime: 1_000 + next(40) as i64,
                        size: next(5_000) as i64 - 1,
                        mode: [0o644, 0o755][next(2)],
                        links: next(3) as i64,
                        ..Meta::UNKNOWN
                    },
                }
            })
            .collect();
        let mut live = Live::from_bytes(number, 0, crate::build(&entries)).expect("live");
        entries.sort_by(|a, b| (b.meta.mtime, &a.path).cmp(&(a.meta.mtime, &b.path)));
        for (row, entry) in entries.into_iter().enumerate() {
            match next(5) {
                0 => drop(live.kill(row)),
                _ => left.push(entry),
            }
        }
        lives.push(live);
    }
    left.sort_by(|a, b| (b.meta.mtime, &a.path).cmp(&(a.meta.mtime, &b.path)));
    let want = crate::build_sorted(&mut |emit| left.iter().for_each(&mut *emit));
    let views: Vec<_> = lives
        .iter()
        .map(|live| live.view().expect("view"))
        .collect();
    let ids = || lives.iter().map(|live| live.ids().expect("ids")).collect();
    let got = crate::build::build_in_memory(&mut Merge::new(&views, ids()));
    // And with maps that say nothing, whose digests are made again.
    let blind = vec![IdMap::default(); 3];
    let again = crate::build::build_in_memory(&mut Merge::new(&views, blind));
    assert_alike(&got, &want);
    assert_alike(&again, &want);
}

fn assert_alike(got: &SegmentBytes, want: &SegmentBytes) {
    assert_eq!(got.ids, want.ids);
    assert_eq!(got.dirs, want.dirs);
    assert_eq!(got.cols, want.cols);
    assert_eq!((&got.spell, &got.fnames), (&want.spell, &want.fnames));
    assert_eq!((&got.porder, &got.norder), (&want.porder, &want.norder));
    assert_eq!((&got.eorder, &got.alive), (&want.eorder, &want.alive));
    assert_eq!(
        (&got.tri_dict, &got.tri_post),
        (&want.tri_dict, &want.tri_post)
    );
}

/// A row whose name's bytes are damaged is left out, and none after it is.
#[test]
fn a_fold_leaves_out_only_the_row_it_cannot_read() {
    let entries: Vec<Entry> = (0..200)
        .map(|i| {
            let path = format!("/a/{}/Ad{i}.txt", i % 5);
            Entry {
                id: EntryId::path_hash(SourceId(0), &path),
                path,
                is_dir: false,
                meta: Meta {
                    mtime: 1_000 + i / 3,
                    ..Meta::UNKNOWN
                },
            }
        })
        .collect();
    let (one, other) = entries.split_at(120);
    let mut damaged = crate::build(one);
    let name = damaged.fnames.windows(5).position(|at| at == b"ad57.");
    damaged.fnames[name.expect("the name")] = 0xff;
    let lives = [damaged, crate::build(other)].map(|b| Live::from_bytes(1, 0, b).expect("live"));
    let views = lives.each_ref().map(|live| live.view().expect("view"));
    let ids = lives.iter().map(|live| live.ids().expect("ids")).collect();
    let got = crate::build::build_in_memory(&mut Merge::new(&views, ids));
    let left: Vec<Entry> = entries
        .iter()
        .filter(|e| e.name() != "Ad57.txt")
        .cloned()
        .collect();
    assert_eq!(left.len(), 199);
    assert_alike(&got, &crate::build(&left));
}
