use super::*;
use crate::lens::scope;

const HOME: &str = "/home/hasan";

/// This machine, small: CACHY holds home and `/usr` but not itself, Depo is
/// a source whole, and a stick waits for an answer.
fn machine() -> Vec<Tile> {
    let roots = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let (cachy, depo, stick) = (
        roots(&["/"]),
        roots(&["/mnt/depo"]),
        roots(&["/run/media/S"]),
    );
    let (home_src, sys_src, depo_src) = (
        roots(&["/home/hasan"]),
        roots(&["/usr"]),
        roots(&["/mnt/depo"]),
    );
    let disk = |id, label, kind, roots, state| crate::disks::DiskIn {
        id,
        label,
        kind,
        fs: "fs",
        roots,
        size: 1,
        state,
        live: false,
        walking: false,
    };
    let ins = [
        disk("c", "CACHY", "system", &cachy, "manual"),
        disk("d", "Depo", "fixed", &depo, "configured"),
        disk("s", "STICK", "removable", &stick, "asking"),
    ];
    let src = |name, roots| crate::disks::SourceIn { name, roots };
    let srcs = [
        src("home", &home_src),
        src("sys", &sys_src),
        src("depo", &depo_src),
    ];
    crate::disks::tiles(&ins, &srcs, |_| None)
}

/// A line's key, as `Tree` makes it: the top's place, then the path.
fn k(top: usize, path: &str) -> String {
    format!("{top}\u{1f}{path}")
}

fn kid(path: &str, files: u64) -> Kid {
    Kid {
        path: path.to_string(),
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        files,
    }
}

fn lines(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            format!(
                "{}{}{} {}{}{}",
                "  ".repeat(r.depth as usize),
                if r.open {
                    "▾"
                } else if r.may_open {
                    "›"
                } else {
                    "·"
                },
                r.label,
                r.count.map_or("?".to_string(), |n| n.to_string()),
                if r.held { " held" } else { "" },
                if r.out { " out" } else { "" },
            )
        })
        .collect()
}

#[test]
fn home_comes_first_then_every_disk_something_is_indexed_on() {
    let t = tops(&machine(), HOME);
    let got: Vec<(&str, &str, &str, Vec<String>)> = t
        .iter()
        .map(|t| (t.path.as_str(), t.label.as_str(), t.icon, t.roots.clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("/home/hasan", "hasan", "home", vec![]),
            (
                "/",
                "CACHY",
                "system",
                vec!["/home/hasan".to_string(), "/usr".to_string()]
            ),
            ("/mnt/depo", "Depo", "fixed", vec![]),
        ],
        "the stick waiting for an answer holds nothing to browse"
    );
    assert_eq!(
        tops(&machine(), "/root").len(),
        2,
        "a home nothing holds is not a top"
    );
}

#[test]
fn a_folders_parent_keeps_a_roots_slash() {
    assert_eq!(parent_of("/"), "/");
    assert_eq!(parent_of("/home"), "/");
    assert_eq!(parent_of("/home/hasan/"), "/home");
    assert_eq!(parent_of("C:/"), "C:/");
    assert_eq!(parent_of("C:/Users"), "C:/");
    assert_eq!(parent_of("C:/Users/x"), "C:/Users");
    assert_eq!(listing("/home/hasan"), "parent:/home/hasan folder:");
    assert_eq!(
        listing("C:/Program Files"),
        "parent:\"C:/Program Files\" folder:"
    );
}

#[test]
fn each_listing_is_asked_once_and_an_open_folder_asks_for_its_own() {
    let tops = tops(&machine(), HOME);
    let mut t = Tree::default();
    // The folder above each top counts it; `/` is its own.
    assert_eq!(t.wanted(&tops), ["/home", "/", "/mnt"]);
    assert!(t.wanted(&tops).is_empty(), "asked twice");
    t.heard("/home", vec![kid("/home/hasan", 900)]);
    t.heard("/", vec![kid("/", 2000), kid("/usr", 600)]);
    t.heard("/mnt", vec![kid("/mnt/depo", 400)]);
    assert!(t.toggle(&k(0, HOME)));
    assert_eq!(t.wanted(&tops), [HOME]);
    // A disk whose own folder is not indexed lists its roots, not a search.
    assert!(t.toggle(&k(1, "/")));
    assert!(t.wanted(&tops).is_empty());
    assert_eq!(
        lines(&t.rows(&tops, &Scope::default(), "")),
        [
            "▾hasan 900",
            "▾CACHY 2000",
            "  ›home/hasan 900",
            "  ›usr 600",
            "›Depo 400",
        ]
    );
}

#[test]
fn folders_are_drawn_by_name_hidden_ones_last_and_an_empty_one_has_no_mark() {
    let tops = tops(&machine(), HOME);
    let mut t = Tree::default();
    t.toggle(&k(0, HOME));
    t.heard(
        HOME,
        vec![
            kid("/home/hasan/.cache", 50),
            kid("/home/hasan/Projeler", 300),
            kid("/home/hasan/belgeler", 7),
            kid("/home/hasan/Ağaç", 2),
        ],
    );
    t.toggle(&k(0, "/home/hasan/belgeler"));
    t.heard("/home/hasan/belgeler", vec![]);
    let rows = t.rows(&tops, &Scope::default(), "");
    assert_eq!(
        lines(&rows[..5]),
        [
            "▾hasan ?",
            "  ›Ağaç 2",
            "  ·belgeler 7",
            "  ›Projeler 300",
            "  ›.cache 50",
        ],
        "an open folder with no folders in it is drawn closed and markless"
    );
}

#[test]
fn a_press_writes_the_place_lens_terms() {
    let p = "/home/hasan/Projeler";
    assert_eq!(
        press("rapor", HOME, p, How::Only).0,
        "under:~/Projeler rapor"
    );
    assert_eq!(
        press("under:~/Projeler rapor", HOME, p, How::Only).0,
        "rapor"
    );
    assert_eq!(
        press("under:~/Belgeler rapor", HOME, p, How::Also).0,
        "under:~/Belgeler|under:~/Projeler rapor"
    );
    // At the head, as the place lens's "Exclude" writes it.
    assert_eq!(
        press("rapor", HOME, p, How::Out).0,
        "!under:~/Projeler rapor"
    );
    assert_eq!(
        press("!under:~/Projeler rapor", HOME, p, How::Out).0,
        "rapor"
    );
}

#[test]
fn the_tree_opens_its_way_to_the_querys_place_once() {
    let tops = tops(&machine(), HOME);
    let mut t = Tree::default();
    let q = "under:~/Projeler/Scour .rs !under:/mnt/depo/tmp";
    let s = scope(q, HOME);
    t.reveal(&tops, &s);
    assert!(t.is_open(&k(0, HOME)), "home, before the disk it is on");
    assert!(t.is_open(&k(0, "/home/hasan/Projeler")));
    assert!(
        !t.is_open(&k(0, "/home/hasan/Projeler/Scour")),
        "the place itself stays closed"
    );
    assert!(!t.is_open(&k(1, "/")));
    assert!(t.is_open(&k(2, "/mnt/depo")));
    assert_eq!(
        t.cursor,
        Some(k(2, "/mnt/depo/tmp")),
        "on the last place opened to"
    );
    // Before the disks come there is nothing to open through, and nothing is
    // marked done: the window draws its first query that early.
    let mut early = Tree::default();
    early.reveal(&[], &s);
    early.reveal(&tops, &s);
    assert!(
        early.is_open(&k(0, "/home/hasan/Projeler")),
        "tried again once the disks came"
    );
    // Closed by hand, it stays closed while the places are the same.
    t.toggle(&k(0, "/home/hasan/Projeler"));
    t.reveal(&tops, &s);
    assert!(!t.is_open(&k(0, "/home/hasan/Projeler")));
    t.heard(HOME, vec![kid("/home/hasan/Projeler", 300)]);
    t.toggle(&k(0, "/home/hasan/Projeler"));
    t.heard(
        "/home/hasan/Projeler",
        vec![kid("/home/hasan/Projeler/Scour", 120)],
    );
    t.heard("/mnt/depo", vec![kid("/mnt/depo/tmp", 3)]);
    let rows = t.rows(&tops, &s, "");
    let held: Vec<&str> = rows
        .iter()
        .filter(|r| r.held)
        .map(|r| r.path.as_str())
        .collect();
    let out: Vec<&str> = rows
        .iter()
        .filter(|r| r.out)
        .map(|r| r.path.as_str())
        .collect();
    assert_eq!(held, ["/home/hasan/Projeler/Scour"]);
    assert_eq!(out, ["/mnt/depo/tmp"]);
}

#[test]
fn counts_follow_the_query_less_its_places_and_a_folder_left_out_holds_none() {
    let tops = tops(&machine(), HOME);
    let mut t = Tree::default();
    t.heard("/home", vec![kid("/home/hasan", 900)]);
    t.toggle(&k(0, HOME));
    t.heard(
        HOME,
        vec![
            kid("/home/hasan/Projeler", 300),
            kid("/home/hasan/Müzik", 40),
        ],
    );
    let counted = counted_by("under:~/Projeler .rs");
    assert_eq!(counted, ".rs");
    assert_eq!(t.to_weigh(&tops, &counted), [HOME, "/", "/mnt/depo"]);
    assert!(t.to_weigh(&tops, &counted).is_empty(), "asked twice");
    let rows = t.rows(&tops, &Scope::default(), &counted);
    assert!(
        rows.iter().all(|r| r.count.is_none()),
        "no count of another query"
    );
    t.weighed(
        &counted,
        HOME,
        120,
        &[("/home/hasan/Projeler".to_string(), 120)],
    );
    // An answer for a query no longer typed is dropped.
    t.weighed("ext:pdf", "/", 5, &[]);
    let rows = t.rows(&tops, &Scope::default(), &counted);
    assert_eq!(
        lines(&rows[..3]),
        ["▾hasan 120", "  ›Müzik 0", "  ›Projeler 120"]
    );
    assert_eq!(rows[3].count, None, "CACHY is still being counted");
    // Nothing but places: the listings' counts, nothing asked.
    assert!(t.to_weigh(&tops, &counted_by("under:~")).is_empty());
    assert_eq!(
        counted_by("content:fatura ext:pdf"),
        "",
        "a count never reads files"
    );
}

#[test]
fn the_keys_walk_open_and_close() {
    let tops = tops(&machine(), HOME);
    let mut t = Tree::default();
    t.heard(HOME, vec![kid("/home/hasan/A", 1), kid("/home/hasan/B", 1)]);
    let rows = |t: &Tree| t.rows(&tops, &Scope::default(), "");
    assert!(!t.key(&rows(&t), Key::Down));
    assert_eq!(
        t.cursor,
        Some(k(0, HOME)),
        "the first key lands on the first row"
    );
    assert!(t.key(&rows(&t), Key::Right), "opened");
    assert!(!t.key(&rows(&t), Key::Right));
    assert_eq!(
        t.cursor,
        Some(k(0, "/home/hasan/A")),
        "into the first child"
    );
    t.key(&rows(&t), Key::Down);
    assert_eq!(t.cursor, Some(k(0, "/home/hasan/B")));
    assert!(!t.key(&rows(&t), Key::Left));
    assert_eq!(t.cursor, Some(k(0, HOME)), "a closed one goes up");
    assert!(t.key(&rows(&t), Key::Left), "closed");
    t.key(&rows(&t), Key::Last);
    assert_eq!(t.cursor, Some(k(2, "/mnt/depo")));
}

#[test]
fn the_switch_counts_what_each_side_wrote() {
    assert_eq!(switch_counts(""), (0, 0));
    assert_eq!(switch_counts("rapor"), (0, 0));
    assert_eq!(
        switch_counts("kind:doc size:>10mb under:~/Belgeler|under:/mnt/depo !under:~/tmp rapor"),
        (2, 3)
    );
    assert_eq!(
        switch_counts("tür:image boyut:=0"),
        (1, 0),
        "an alias the parser knows"
    );
    assert_eq!(switch_counts("empty: !kind:code"), (2, 0));
}
