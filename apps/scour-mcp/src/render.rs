//! Turning a reply into text a model reads, compactly: no box drawing, no
//! repeated absolute prefixes, totals stated once. What is never trimmed is the
//! part saying an answer is incomplete — a model that cannot tell a full listing
//! from a truncated one draws confident wrong conclusions from it.

use humansize::{BINARY, format_size};
use scour_core::{Error, Kind, Role, Span, TreeNode};
use scour_proto::Response;

/// How far a `content:` reading got, and what it did not read: a file not
/// read is not a file without the words.
fn reading_said(reading: &scour_core::Reading) -> String {
    use scour_core::ReadingStage::{Done, Paused, Running};
    let mut out = format!(
        "\n{} files read for their words{}.",
        reading.files,
        match reading.stage {
            Running => ", and still reading: ask again for more",
            Paused => ", and stopped before the last candidate",
            Done => ", every candidate",
        }
    );
    let u = &reading.unread;
    let not_read: Vec<String> = [
        (u.too_big, "over the size bound"),
        (u.unreadable, "could not be read"),
        (
            u.no_reader,
            "PDF or legacy Office documents, no document reader being installed",
        ),
        (u.locked, "locked by another program"),
        (
            u.offline,
            "not downloaded (cloud placeholders and fetching FUSE mounts)",
        ),
        (
            u.no_text,
            "documents with no text layer (scans; there is no OCR)",
        ),
        (
            u.broken,
            "documents that would not open (damaged, encrypted or misnamed)",
        ),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    if !not_read.is_empty() {
        out.push_str(&format!(
            " Not read, so they may hold the words: {}.",
            not_read.join("; ")
        ));
    }
    out
}

pub fn human(r: &Response) -> String {
    match r {
        Response::Search(s) => {
            let mut out = String::new();
            for h in &s.hits {
                out.push_str(&format!(
                    "{}  {}  {}\n",
                    // The folder's total, so disk usage need not be called per
                    // row. `~` means the size of what the index holds, and the
                    // scan rules leave build trees out.
                    match (h.is_dir, h.under) {
                        (true, Some(u)) =>
                            format!("{:>9}", format!("~{}", format_size(u.disk, BINARY))),
                        (true, None) => "dir ".to_owned(),
                        (false, _) => format!("{:>9}", format_size(h.meta.size as u64, BINARY)),
                    },
                    day(h.meta.mtime),
                    h.path
                ));
            }
            let total = if s.capped {
                format!("{}+", s.total)
            } else {
                s.total.to_string()
            };
            out.push_str(&format!(
                "\n{} shown of {total} matches ({:.1} ms).",
                s.hits.len(),
                s.took_us as f64 / 1000.0
            ));
            if (s.hits.len() as u64) < s.total {
                out.push_str(" Ask for a later offset, or narrow the query.");
            }
            if let Some(similar) = &s.similar {
                out.push_str(&format!(
                    "\nNothing has exactly that name. {}{} files are named nearly so — search for `{}` to see them.",
                    similar.total,
                    if similar.capped { "+" } else { "" },
                    similar.query
                ));
            }
            if let Some(reading) = &s.reading {
                out.push_str(&reading_said(reading));
            }
            out
        }
        Response::Count {
            total,
            capped,
            took_us: _,
            // `warning` appends for every reply alike, so no arm can forget one.
            misread: _,
        } => {
            if *capped {
                format!("At least {total} matches (counting stopped at the cap).")
            } else {
                format!("{total} matches.")
            }
        }
        Response::Grep(g) => {
            let mut out = String::new();
            for file in &g.files {
                out.push_str(&file.path);
                out.push('\n');
                for hit in &file.hits {
                    match hit.line {
                        Some(line) => out.push_str(&format!("  {line}: {}\n", hit.text)),
                        None => out.push_str(&format!("  @{}: {}\n", hit.offset, hit.text)),
                    }
                }
                if file.more {
                    out.push_str("  … more in this file\n");
                }
            }
            out.push_str(&format!(
                "{} files with a find; {} of {}{} candidates read, {}.",
                g.files.len(),
                g.scanned,
                g.candidates,
                if g.capped { "+" } else { "" },
                format_size(g.read, BINARY),
            ));
            // Said, because a file not read is not a file without it.
            for (n, what) in [
                (g.binary, "skipped as not text (pass binary to read them)"),
                (g.too_big, "skipped as over 64 MB"),
                (g.unreadable, "could not be read"),
                (
                    g.header_only,
                    "skipped as pictures, sound, video or disk images (a hex pattern reads them)",
                ),
                (
                    g.no_reader,
                    "skipped as PDF or legacy Office documents, no document reader being installed (pass binary to search their raw bytes)",
                ),
                (g.locked, "locked by another program"),
                (
                    g.offline,
                    "not downloaded (cloud placeholders and FUSE mounts such as rclone or sshfs; reading would download them)",
                ),
                (
                    g.no_text,
                    "documents with no text layer (scans; there is no OCR)",
                ),
                (
                    g.broken,
                    "documents that would not open (damaged, encrypted or misnamed)",
                ),
            ] {
                if n > 0 {
                    out.push_str(&format!(" {n} {what}."));
                }
            }
            match g.next {
                Some(next) => out.push_str(&format!(
                    " Stopped early: call again with from={next} to go on."
                )),
                None => out.push_str(" Every candidate was looked at."),
            }
            out
        }
        Response::Duplicates {
            groups,
            candidates,
            waste,
            proven,
            read,
            unconfirmed,
        } => {
            if groups.is_empty() {
                return format!(
                    "No duplicates among the {candidates} files at or above the size floor."
                );
            }
            let mut out = String::new();
            for g in groups {
                out.push_str(&format!(
                    "{} reclaimable — {} copies of {} ({})\n",
                    format_size(g.waste, BINARY),
                    g.paths.len(),
                    format_size(g.size, BINARY),
                    // Never "identical" unless read and compared: the caller may
                    // be about to delete one of these.
                    match g.certainty.as_str() {
                        "content" => "read and compared, identical",
                        "edges" => "same size and same first and last 4 KB, not fully compared",
                        _ => "same size only, nothing read",
                    }
                ));
                for p in &g.paths {
                    out.push_str(&format!("  {p}\n"));
                }
            }
            out.push_str(&format!(
                "\n{} confirmed reclaimable — read and compared. {} more only shares a size \
                 with something and was NOT verified. {candidates} candidates, {} read.",
                format_size(*proven, BINARY),
                format_size(waste.saturating_sub(*proven), BINARY),
                format_size(*read, BINARY),
            ));
            if *unconfirmed > 0 {
                out.push_str(&format!(
                    " {unconfirmed} group(s) were NOT confirmed by reading — treat those as \
                     candidates, not as duplicates."
                ));
            }
            out
        }
        // Unreachable: no settings tool, and a write is refused as mutating.
        Response::Settings(_) => "settings are not part of this surface.".into(),
        Response::Facets(f) => {
            if f.facets.is_empty() {
                return "Nothing matched.".into();
            }
            let mut out = String::new();
            for x in &f.facets {
                let key = if x.key.is_empty() {
                    "(no extension)"
                } else {
                    &x.key
                };
                out.push_str(&format!("{:>9}  {key}\n", x.count));
            }
            // Left as the token: what a model does with `build` is write
            // `kind:build`.
            if f.capped {
                out.push_str("(counts are a lower bound: the scan hit its cap)\n");
            }
            out
        }
        // No tool reaches this yet; rendered so the day one does, it prints.
        Response::Preview(l) => {
            let mut out = format!("{} · {} · {} bytes\n", l.shape, l.kind, l.len);
            if !l.head.is_empty() {
                out.push('\n');
                out.push_str(&l.head);
                if l.cut {
                    out.push_str("\n[…]");
                }
            }
            out
        }
        // No tool asks for it; the words of it, should one.
        Response::Flow(f) => f.text(),
        // Marked: only one of the two halves can be edited at all.
        Response::Rules {
            builtin_paths,
            builtin_dirs,
            builtin_files,
            config_paths,
            config_dirs,
            config_files,
            config_allow,
            added_paths,
            added_dirs,
            added_files,
            added_allow,
            off,
        } => {
            let mut out = String::new();
            for (what, kind, list) in [
                ("builtin path", "path", builtin_paths),
                ("builtin dir", "dir", builtin_dirs),
                ("builtin file", "file", builtin_files),
                ("config path", "path", config_paths),
                ("config dir", "dir", config_dirs),
                ("config file", "file", config_files),
                ("config allow", "allow", config_allow),
                ("added path", "path", added_paths),
                ("added dir", "dir", added_dirs),
                ("added file", "file", added_files),
                ("added allow", "allow", added_allow),
            ] {
                for v in list {
                    // A third column only where there is something to say: a
                    // switched-off rule would otherwise read as in force.
                    let id = scour_settings::rule_id(kind, v);
                    let state = if off.iter().any(|o| o.eq_ignore_ascii_case(&id)) {
                        "\toff"
                    } else {
                        ""
                    };
                    out.push_str(&format!("{what}\t{v}{state}\n"));
                }
            }
            out
        }
        Response::Volumes { disks, .. } => {
            let mut out = String::new();
            for d in disks {
                let v = &d.volume;
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\n",
                    d.state.as_str(),
                    v.kind.as_str(),
                    v.roots.join(" "),
                    v.name()
                ));
            }
            out
        }
        Response::Places(p) => {
            let mut out = format!("home: {}\n", p.home);
            for place in &p.places {
                out.push_str(&format!("{}\t{}\n", place.label, place.path));
            }
            // The volumes that record nothing: an access time off a `noatime`
            // mount is the day the file was made.
            let silent: Vec<&str> = p
                .mounts
                .iter()
                .filter(|m| !m.reads)
                .map(|m| m.at.as_str())
                .collect();
            if !silent.is_empty() {
                out.push_str(&format!(
                    "\nread times are not recorded under: {}\n",
                    silent.join(", ")
                ));
            }
            out
        }
        Response::Usage(u) => {
            let mut out = String::new();
            let row = |out: &mut String, d: &scour_core::DirUsage| {
                out.push_str(&format!(
                    "{:>10}  {:>10}  {:>9}  {}\n",
                    format_size(d.bytes, BINARY),
                    format_size(d.disk, BINARY),
                    d.files,
                    d.path
                ));
            };
            out.push_str("      size    on disk      files  path\n");
            row(&mut out, &u.root);
            for c in &u.children {
                row(&mut out, c);
            }
            if u.child_count as usize > u.children.len() {
                out.push_str(&format!(
                    "({} of {} child folders shown, largest first)\n",
                    u.children.len(),
                    u.child_count
                ));
            }
            // A total that folds hard links where the shell's does not would
            // disagree with `du -l` for no visible reason.
            out.push_str("(a hard-linked file is counted once, as du counts it)\n");
            out
        }
        // Never asked alone: a tool puts it beside another question and says both.
        Response::Coverage(c) => crate::coverage::after(c),
        Response::Tree { root, took_us: _ } => {
            let mut out = String::new();
            tree(root, 0, &mut out);
            out
        }
        Response::Stat(e) => {
            let mut out = format!("{}\n", e.path);
            out.push_str(&format!("  type      {}\n", kind_word(e.kind())));
            if e.is_dir {
                if e.meta.items >= 0 {
                    out.push_str(&format!("  items     {}\n", e.meta.items));
                }
            } else {
                out.push_str(&format!(
                    "  size      {}\n",
                    format_size(e.meta.size as u64, BINARY)
                ));
            }
            out.push_str(&format!("  modified  {}\n", day(e.meta.mtime)));
            out.push_str(&format!("  created   {}\n", day(e.meta.ctime)));
            let mode = scour_core::mode_string(e.meta.mode);
            if !mode.is_empty() {
                out.push_str(&format!("  mode      {mode}\n"));
            }
            out
        }
        Response::Explain {
            description,
            needs_content,
            // A model reads the sentence; the colouring is for a search box.
            ..
        } => {
            let mut out = format!("The query means: {description}");
            if *needs_content {
                out.push_str("\nIt reads file contents: the files the rest of the query names are opened, so narrow it.");
            }
            out
        }
        Response::Sources { sources } => {
            if sources.is_empty() {
                return "Nothing is indexed.".into();
            }
            let mut out = String::from("Indexed:\n");
            for s in sources {
                for r in &s.roots {
                    out.push_str(&format!("  {r}\n"));
                }
            }
            out.push_str("Paths outside these are not in the index and will never be found.\n");
            out
        }
        Response::Status(s) => {
            let mut out = format!(
                "{} entries, {} on disk.",
                s.entries,
                format_size(s.index_bytes, BINARY)
            );
            if s.cold {
                out.push_str(" The index is empty — nothing has been scanned yet.");
            } else if s.scanning {
                out.push_str(&format!(
                    " A scan is running ({} seen so far), so results may be incomplete.",
                    s.scanned
                ));
            }
            out
        }
        Response::Stats(s) => format!(
            "{} entries ({} folders), {} on disk, contents {}.",
            s.entries,
            s.dirs,
            format_size(s.bytes_on_disk, BINARY),
            if s.has_content {
                "indexed"
            } else {
                "not indexed"
            }
        ),
        Response::Maintained(m) => format!("{:?} finished in {} ms.", m.level, m.took_ms),
        Response::Accepted => "Accepted.".into(),
        Response::Texts {
            on,
            documents,
            no_text,
            failed,
            reader,
            ..
        } => match (reader, on) {
            (false, _) => "No document reader is installed.".into(),
            (true, false) => "Documents' text is read at each search, not kept.".into(),
            (true, true) => format!(
                "{documents} documents' text kept, {no_text} without text, {failed} that would not open."
            ),
        },
        Response::Text { text } => text.clone(),
        // No tool asks for it: what the service keeps and what it costs is the
        // owner's panel, not a question a model needs to put.
        Response::Resources(_) => String::new(),
        // No export tool is exposed: a model must not be handed two hundred
        // megabytes through a context window, and answering with a filename
        // instead would make it the only tool here that writes to disk.
        Response::ExportChunk { .. } | Response::ExportDone { .. } => String::new(),
        // This one cannot arrive at all: `Request::Thumbnails` is mutating, and
        // `call` refuses those before the socket, so a model cannot start image
        // decoders on files it chose.
        Response::Thumbnails(_) => String::new(),
        // No tool asks for one file's copies: `scour_duplicates` answers the
        // question for a whole folder, and proves what it says.
        Response::Copies { .. } => String::new(),
    }
}

fn tree(node: &TreeNode, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    if node.is_dir {
        out.push_str(&format!(
            "{pad}{}/  ({} entries)\n",
            node.name, node.children
        ));
    } else {
        out.push_str(&format!(
            "{pad}{}  {}\n",
            node.name,
            format_size(node.size as u64, BINARY)
        ));
    }
    for c in &node.nodes {
        tree(c, depth + 1, out);
    }
    // Never trimmed: a partial listing read as complete means the missing files
    // are concluded not to exist.
    if node.truncated {
        let left = node.children.saturating_sub(node.nodes.len() as u64);
        out.push_str(&format!(
            "{pad}  … {left} more not shown{}\n",
            if node.nodes.is_empty() {
                " (ask for this path to see them)"
            } else {
                ""
            }
        ));
    }
}

/// What the engine could not read as written, if anything: without it a misread
/// term answers `0 matches.` and reads as an understood query. [`Role::BadValue`]
/// only — `UnknownField` is what `http://example.com` and `12:30` legitimately are.
pub fn warning(r: &Response, query: Option<&str>) -> String {
    let (Some(query), Some(misread)) = (query, misread_of(r)) else {
        return String::new();
    };
    let mut terms: Vec<&str> = Vec::new();
    for s in misread.iter().filter(|s| s.role == Role::BadValue) {
        let term = s.term_of(query);
        if !term.is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
    }
    if terms.is_empty() {
        return String::new();
    }
    format!(
        "\n\nNote: {} not read as {} — the whole term was searched for as \
         ordinary text, so this answer is about a different question than the \
         one you meant. Call scour_syntax for the field's accepted values.",
        terms
            .iter()
            .map(|t| format!("`{t}` was"))
            .collect::<Vec<_>>()
            .join(", "),
        if terms.len() == 1 {
            "a filter"
        } else {
            "filters"
        },
    )
}

fn misread_of(r: &Response) -> Option<&[Span]> {
    match r {
        Response::Search(s) => Some(&s.misread),
        Response::Count { misread, .. } => Some(misread),
        Response::Facets(f) => Some(&f.misread),
        _ => None,
    }
}

/// The English text of a typed failure, plus what to do about it: told only "the
/// index is not ready yet", a model will give up or retry forever.
pub fn failure(e: &Error) -> String {
    let advice = match e {
        Error::QueryTooShort { .. } => {
            " Use at least three characters, or narrow with a field like ext: or under:."
        }
        Error::ContentNotIndexed => " This index holds file names, not document contents.",
        Error::NotIndexed => " The first scan has not finished. Try again shortly.",
        Error::NotFound { .. } => " Check the path, or call scour_sources to see what is indexed.",
        Error::Unreachable { .. } => {
            " Nothing answered at that path: either the service is not running, or it \
             listens elsewhere — `scour where` prints the path it expects, and `--socket` \
             names another."
        }
        _ => "",
    };
    format!("{e}.{advice}")
}

/// The word for a kind, straight from `Kind::msgid()` and not through the
/// catalogue: this surface is English by design.
fn kind_word(k: Kind) -> String {
    k.msgid().to_lowercase()
}

/// `YYYY-MM-DD`. The time of day is rarely what is being asked and doubles the
/// width of every row.
fn day(secs: i64) -> String {
    if secs <= 0 {
        return "??????????".into();
    }
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", if m <= 2 { y + 1 } else { y })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{Facet, FacetResponse, Hit, SearchResponse};

    #[test]
    fn a_truncated_listing_always_says_so() {
        let node = TreeNode {
            name: "u".into(),
            path: "/home/u".into(),
            is_dir: true,
            kind: Kind::Dir,
            size: 0,
            mtime: 0,
            children: 1_000,
            nodes: Vec::new(),
            truncated: true,
        };
        let out = human(&Response::Tree {
            root: node,
            took_us: 0,
        });
        assert!(out.contains("1000 more not shown"), "{out}");
    }

    #[test]
    fn a_capped_count_is_reported_as_a_floor() {
        assert!(
            human(&Response::Count {
                total: 10_000,
                capped: true,
                misread: Vec::new(),
                took_us: 0,
            })
            .starts_with("At least")
        );
        assert_eq!(
            human(&Response::Count {
                total: 7,
                capped: false,
                misread: Vec::new(),
                took_us: 0,
            }),
            "7 matches."
        );
    }

    #[test]
    fn a_partial_page_tells_the_caller_there_is_more() {
        let hit = Hit {
            id: scour_core::EntryId::path_hash(scour_core::SourceId(0), "/a"),
            path: "/a".into(),
            is_dir: false,
            kind: Kind::File,
            meta: scour_core::Meta {
                size: 10,
                mtime: 1_769_817_600,
                ..scour_core::Meta::UNKNOWN
            },
            under: None,
            found: Vec::new(),
            twins: 0,
        };
        let out = human(&Response::Search(SearchResponse {
            hits: vec![hit],
            total: 500,
            capped: false,
            took_us: 1_200,
            fast_path: true,
            rows_visited: 0,
            rows_built: 0,
            misread: Vec::new(),
            similar: None,
            elsewhere: None,
            reading: None,
        }));
        assert!(out.contains("1 shown of 500"), "{out}");
        assert!(out.contains("narrow the query"), "{out}");
        assert!(out.contains("2026-01-31"), "{out}");
    }

    #[test]
    fn a_reading_says_what_it_did_not_read() {
        let out = human(&Response::Search(SearchResponse {
            reading: Some(scour_core::Reading {
                files: 40,
                stage: scour_core::ReadingStage::Done,
                unread: scour_core::Unread {
                    too_big: 2,
                    broken: 1,
                    binary: 9,
                    ..Default::default()
                },
            }),
            ..SearchResponse::default()
        }));
        assert!(
            out.contains("40 files read for their words, every candidate."),
            "{out}"
        );
        assert!(
            out.contains(
                "may hold the words: 2 over the size bound; 1 documents that would not open"
            ),
            "{out}"
        );
        assert!(!out.contains('9'), "not text is not said: {out}");
    }

    #[test]
    fn failures_carry_advice_a_caller_can_act_on() {
        let out = failure(&Error::QueryTooShort { need: 3 });
        assert!(out.contains("three characters"), "{out}");
        assert!(failure(&Error::Unreachable { detail: "x".into() }).contains("not running"));
    }

    #[test]
    fn empty_facets_say_so_rather_than_returning_nothing() {
        assert_eq!(
            human(&Response::Facets(FacetResponse::default())),
            "Nothing matched."
        );
        let f = FacetResponse {
            groups: Vec::new(),
            total: 0,
            facets: vec![Facet {
                key: "rs".into(),
                count: 3,
            }],
            by: scour_core::FacetBy::Ext { top: 10 },
            capped: false,
            took_us: 0,
            misread: Vec::new(),
        };
        assert!(human(&Response::Facets(f)).contains("rs"));
    }
}
