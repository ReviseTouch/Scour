//! The obviously-correct answer: every predicate written the slow, direct way.
//! Nothing is indexed, nothing terminates early, nothing is capped — a reference
//! that shares a trick with the thing it checks is not a reference.

use scour_core::text::{DefaultFolder, Folder, Unaccented};
use scour_core::{Ast, Cmp, Entry, Hit, Match, SortKey, TimeField, mistakes_allowed};
use scour_query::glob_matches;

/// Does this entry satisfy the query?
pub fn matches(e: &Entry, ast: &Ast) -> bool {
    ast.groups.iter().all(|g| {
        g.alts
            .iter()
            .any(|(neg, m)| matches_one(e, m, ast.exact_accents, ast.strict_typos) != *neg)
    })
}

/// The stored number a query names — the brute-force twin of the index's own
/// `num_field`, so the two can be compared row for row.
fn num_of(e: &Entry, f: scour_core::NumField) -> i64 {
    use scour_core::NumField as N;
    match f {
        N::Mode => e.meta.mode,
        N::Uid => e.meta.uid,
        N::Gid => e.meta.gid,
        N::Items => e.meta.items,
        N::Disk => e.meta.disk,
    }
}

/// Does `name` hold `term`, or something within `edits` of it? Spelled right,
/// anywhere; misspelt, only in a part that begins where a word of the name
/// begins, two neighbours swapped counting as one. `strict` holds each prefix
/// of the term to what a term that long is forgiven. The whole table, a cell
/// at a time.
fn near(term: &str, name: &str, edits: usize, strict: bool) -> bool {
    if name.contains(term) {
        return true;
    }
    const NONE: usize = usize::MAX / 2;
    let t: Vec<char> = term.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let allowed = |i: usize| {
        if strict {
            let prefix: String = t[..i].iter().collect();
            edits.min(usize::from(mistakes_allowed(&prefix)))
        } else {
            edits
        }
    };
    let mut d = vec![vec![NONE; n.len() + 1]; t.len() + 1];
    for (j, cell) in d[0].iter_mut().take(n.len()).enumerate() {
        if word_starts(&n, j) {
            *cell = 0;
        }
    }
    for i in 1..=t.len() {
        d[i][0] = d[i - 1][0].saturating_add(1);
        for j in 1..=n.len() {
            let cost = usize::from(t[i - 1] != n[j - 1]);
            let mut best = d[i - 1][j]
                .saturating_add(1)
                .min(d[i][j - 1].saturating_add(1))
                .min(d[i - 1][j - 1].saturating_add(cost));
            if i > 1
                && j > 1
                && t[i - 1] == n[j - 2]
                && t[i - 2] == n[j - 1]
                && d[i - 2][j - 2].saturating_add(1) <= allowed(i - 1)
            {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
        for cell in &mut d[i] {
            if *cell > allowed(i) {
                *cell = NONE;
            }
        }
    }
    d[t.len()].iter().any(|&c| c < NONE)
}

/// A word begins at the first character, after anything not a letter or a
/// digit, and where letters and digits meet.
fn word_starts(name: &[char], j: usize) -> bool {
    let c = name[j];
    c.is_alphanumeric()
        && j.checked_sub(1).is_none_or(|p| {
            let p = name[p];
            !p.is_alphanumeric() || p.is_numeric() != c.is_numeric()
        })
}

fn matches_one(e: &Entry, m: &Match, exact: bool, strict: bool) -> bool {
    // A name as its letters are, and without their marks. A term is asked of
    // the second unless accents are exact or it carries a mark itself.
    let cased = DefaultFolder.fold(e.name());
    let bare = Unaccented.fold(e.name());
    let marked = |t: &str| exact || Unaccented::of_folded(t) != t;
    let name = |t: &str| if marked(t) { &cased } else { &bare };
    match m {
        Match::NameContains(t) => name(t).contains(t.as_str()),
        Match::NameGlob(p) => glob_matches(p, name(p)),
        Match::PathContains(t) if marked(t) => DefaultFolder.fold(&e.path).contains(t.as_str()),
        Match::PathContains(t) => Unaccented.fold(&e.path).contains(t.as_str()),
        Match::NameNear(t, edits) => near(
            &Unaccented::of_folded(t),
            &bare,
            usize::from(*edits),
            strict,
        ),
        Match::NameLetters(t) => {
            let mut letters = bare.chars();
            Unaccented::of_folded(t)
                .chars()
                .all(|want| letters.any(|c| c == want))
        }
        Match::Under(d) => {
            let d = d.trim_end_matches('/');
            e.path.len() > d.len()
                && e.path.starts_with(d)
                && (d.is_empty() || e.path.as_bytes().get(d.len()) == Some(&b'/'))
        }
        Match::ParentIs(d) => {
            e.parent() == d.trim_end_matches('/') || (d == "/" && e.parent() == "/")
        }
        // An extension is compared without marks whatever the query says.
        Match::Ext(list) => list.iter().any(|x| Unaccented::of_folded(x) == e.ext()),
        Match::IsDir(want) => e.is_dir == *want,
        Match::Size(cmp, v) => cmp.holds(e.meta.size, *v),
        Match::Num(f, cmp, v) => cmp.holds(num_of(e, *f), *v),
        Match::NameLen(cmp, v) => cmp.holds(e.name().chars().count() as i64, *v),
        Match::NameContainsCased(t) => e.name().contains(t.as_str()),
        Match::Depth(cmp, v) => cmp.holds(e.path.bytes().filter(|&b| b == b'/').count() as i64, *v),
        // Compiled per call: what the index must not do and a reference should.
        Match::Regex(p) => regex::Regex::new(p).is_ok_and(|re| re.is_match(name(p))),
        Match::Bits {
            field,
            mask,
            want,
            any,
        } => {
            let got = num_of(e, *field) & mask;
            if *any { got != 0 } else { got == *want }
        }
        Match::Kind(k) => k.contains(&e.kind()),
        Match::Time(f, cmp, v) => {
            let got = match f {
                TimeField::Modified => e.meta.mtime,
                TimeField::Created => e.meta.ctime,
                TimeField::Accessed => e.meta.atime,
            };
            match cmp {
                // Equality on a timestamp means the calendar day it names.
                Cmp::Eq => got >= *v && got < *v + 86_400,
                c => c.holds(got, *v),
            }
        }
        Match::Own => scour_core::is_own(&e.path),
        // Nothing extracts content yet, so nothing can contain any.
        Match::ContentContains(_) | Match::InZip { .. } => false,
    }
}

/// The first `limit` results, in the requested order, computed by looking at
/// everything.
pub fn brute_force(
    entries: &[Entry],
    ast: &Ast,
    sort: SortKey,
    desc: bool,
    limit: usize,
) -> Vec<Hit> {
    let mut hits: Vec<Hit> = entries
        .iter()
        .filter(|e| matches(e, ast))
        .map(Hit::from)
        .collect();
    hits.sort_unstable_by(|a, b| {
        let o = match sort {
            // Relevance is not modelled here: a second implementation would
            // only prove two copies of one idea agree.
            SortKey::Relevance => std::cmp::Ordering::Equal,
            SortKey::Name => Unaccented.fold(a.name()).cmp(&Unaccented.fold(b.name())),
            SortKey::Path => a.path.cmp(&b.path),
            SortKey::Ext => scour_core::ext_of(a.name()).cmp(&scour_core::ext_of(b.name())),
            SortKey::Size => a.meta.size.cmp(&b.meta.size),
            SortKey::Modified => a.meta.mtime.cmp(&b.meta.mtime),
            SortKey::Created => a.meta.ctime.cmp(&b.meta.ctime),
            SortKey::Accessed => a.meta.atime.cmp(&b.meta.atime),
            SortKey::Kind => a.kind.cmp(&b.kind),
            SortKey::Mode => a.meta.mode.cmp(&b.meta.mode),
            SortKey::Uid => a.meta.uid.cmp(&b.meta.uid),
            SortKey::Gid => a.meta.gid.cmp(&b.meta.gid),
            SortKey::Disk => a.meta.disk.cmp(&b.meta.disk),
        };
        let o = if desc { o.reverse() } else { o };
        // Ties break the way the index stores rows: newest first, then path.
        // Path alone would make an engine walk a hundred-thousand-row tie group
        // — sorting by kind — to name the first forty.
        o.then_with(|| b.meta.mtime.cmp(&a.meta.mtime))
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{EntryId, Meta, SourceId};
    use scour_query::parse_at;

    fn e(path: &str, is_dir: bool, size: i64, mtime: i64) -> Entry {
        Entry {
            id: EntryId::path_hash(SourceId(0), path),
            path: path.into(),
            is_dir,
            meta: Meta {
                size,
                mtime,
                ctime: mtime,
                atime: mtime,
                mode: if is_dir { 0o40755 } else { 0o100644 },
                ..Meta::UNKNOWN
            },
        }
    }

    fn tree() -> Vec<Entry> {
        vec![
            e("/p/src", true, 0, 300),
            e("/p/src/main.rs", false, 2_000, 200),
            e("/p/src/lib.rs", false, 5_000, 100),
            e("/p/RAPOR.pdf", false, 9_000_000, 400),
            e("/p/tmp.log", false, 10, 500),
        ]
    }

    #[test]
    fn the_reference_agrees_with_the_language() {
        let t = tree();
        let hits = |q: &str| -> Vec<String> {
            brute_force(&t, &parse_at(q, 1_000), SortKey::Path, false, 100)
                .into_iter()
                .map(|h| h.path)
                .collect()
        };
        assert_eq!(hits("ext:rs"), vec!["/p/src/lib.rs", "/p/src/main.rs"]);
        assert_eq!(hits("folder:"), vec!["/p/src"]);
        assert_eq!(hits("*.pdf"), vec!["/p/RAPOR.pdf"]);
        assert_eq!(
            hits("rapor"),
            vec!["/p/RAPOR.pdf"],
            "matching is case-folded"
        );
        assert_eq!(hits("size:>1mb"), vec!["/p/RAPOR.pdf"]);
        assert_eq!(hits("ext:rs !main"), vec!["/p/src/lib.rs"]);
        assert_eq!(hits("path:src ext:rs").len(), 2);
        assert_eq!(hits("content:anything"), Vec::<String>::new());
    }

    #[test]
    fn ordering_is_total_and_reversible() {
        let t = tree();
        let by = |k, desc| -> Vec<String> {
            brute_force(&t, &parse_at("", 0), k, desc, 100)
                .into_iter()
                .map(|h| h.path)
                .collect()
        };
        let asc = by(SortKey::Size, false);
        let mut desc = by(SortKey::Size, true);
        desc.reverse();
        assert_eq!(asc, desc, "reversing the order must reverse the list");
        assert_eq!(by(SortKey::Modified, true)[0], "/p/tmp.log", "newest first");
    }
}
