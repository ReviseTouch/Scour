//! One term compiled against a segment, and a row tested against it.

use super::*;
use crate::columns::Field;
use crate::dirs::DirScope;
use crate::near::{Letters, Near};
use scour_core::text::{Folder, Unaccented};
use scour_core::{Cmp, Match, Place};
use std::borrow::Cow;

/// **Not boxed, and clippy is told so.** A `Test` is evaluated per row of a walk
/// that reaches two million: the largest variant is a few words wide, where
/// boxing would cost an allocation and a pointer chase on every row.
#[allow(clippy::large_enum_variant)]
/// One condition, compiled against this segment.
#[derive(Debug, Clone)]
pub(super) enum Test {
    /// A column compared to a number. The cheapest thing there is.
    Num {
        field: Field,
        cmp: Cmp,
        value: i64,
        span: i64,
    },
    /// The directory number falls in this scope: `under:` and `parent:`, both
    /// resolved once by the directory table.
    DirIn(DirScope),
    /// A column masked and compared: permissions, and the type bits. Its own test
    /// because the zone map cannot help — a block whose modes run from 0o100644
    /// to 0o100755 says nothing about a bit in the middle.
    Bits {
        field: Field,
        mask: i64,
        want: i64,
        any: bool,
    },
    /// The path is this deep, counting components from the root. Carries the
    /// depth of every directory, which the segment keeps from the first such
    /// query on — half a megabyte at 255,089 directories.
    Depth {
        depths: std::sync::Arc<[u16]>,
        cmp: Cmp,
        value: i64,
    },
    /// The name is this many characters long.
    NameLen { cmp: Cmp, value: i64 },
    /// The name contains this, spelled exactly. Asked of the fold first, which
    /// the walk already carries and the trigram index is keyed on: a spelling is
    /// rebuilt from its block's start, and only for a name whose fold holds it.
    NameHasCased(Box<Spelled>),
    /// The name matches this pattern. The most expensive test there is and priced
    /// that way: an automaton over every name that reaches it, and nothing a
    /// trigram index can read narrows a regular expression.
    Regex(Box<regex::Regex>),
    /// The same, of the name with its marks: the pattern has one, or accents
    /// are exact. Dearer again by a spelling read for a name that has any.
    RegexMarked(Box<regex::Regex>),
    /// The name contains this **with its marks** — `şirket`, typed so, or any
    /// term when accents are exact. Asked of the fold first, as `case:` is.
    /// Boxed: two searchers would double what every other test is moved as.
    NameHasMarked(Box<Spelled>),
    /// The wildcard pattern, of the name with its marks; `folded` is the
    /// pattern without them, for what the fold and the trigram index can say.
    NameGlobMarked { want: String, folded: Wild },
    /// Some part of the name is within a few typing mistakes of the term, and
    /// the name then holds one of the `halves`, if there are any.
    NameNear {
        near: Box<Near>,
        halves: Vec<Needle>,
    },
    /// The name holds these letters in this order.
    NameLetters(Letters),
    /// The kind column is any one of these. A bitset over the discriminants, so
    /// the test stays a shift and a mask however many kinds were named.
    KindIn(u16),
    /// The name contains this, case-folded. A prebuilt searcher rather than the
    /// string: `str::contains` constructs a Two-Way searcher on every call, and
    /// this is called once a row where the walk cannot stop early.
    NameHas(Needle),
    /// The name ends with these folded bytes, for an anchored `*suffix` glob.
    NameEndsWith(Ending),
    /// The name matches this wildcard pattern, anchored end to end.
    NameGlob(Wild),
    /// The extension, taken from the name, is one of these. Directories have none.
    /// `ends` are the same as endings with their dot, for a list short enough
    /// to be looked for in a block's names; empty for a longer one.
    Ext {
        list: Vec<String>,
        ends: Vec<Ending>,
    },
    /// Which directories hold the term, and what a row's name has to start with
    /// for a match that straddles the last separator. See [`PathSet`].
    PathIn(std::sync::Arc<PathSet>),
    /// Whose the row is: its folder's place, then its own name.
    Own(std::sync::Arc<[Place]>),
    /// Matches nothing. What an impossible condition compiles to — an `under:`
    /// naming a directory that is not in the table, say.
    Never,
}

impl Test {
    /// Roughly what this costs to evaluate, in the units that matter: whether
    /// it reads a column, folds a name, or builds a path.
    pub(super) fn cost(&self) -> u32 {
        match self {
            Test::Never => 0,
            Test::Num { .. } | Test::DirIn(_) | Test::KindIn(_) | Test::Bits { .. } => 1,
            Test::Depth { .. } => 2,
            Test::Ext { .. } | Test::NameEndsWith(_) => 3,
            // Two bitmap lookups and, rarely, a prefix test — dearer than a
            // number and cheaper than a name search.
            Test::PathIn(_) => 8,
            Test::NameHas(_) | Test::NameGlob(_) => 10,
            Test::NameHasMarked(_) | Test::NameGlobMarked { .. } => 12,
            // From here on a name at a time, where a term is one search a block.
            Test::NameLen { .. } => 14,
            Test::NameLetters(_) => 16,
            Test::Own(_) => 18,
            Test::NameHasCased(_) => 20,
            Test::NameNear { .. } => 30,
            Test::Regex(_) => 60,
            Test::RegexMarked(_) => 80,
        }
    }
}

/// How deep a row of this folder is: a level below it.
pub(super) fn depth_in(depths: &[u16], dir: i64) -> i64 {
    depths.get(dir as usize).map_or(0, |&d| i64::from(d) + 1)
}

/// Whose the folder is; one the table lacks is somebody's.
pub(super) fn place_in(places: &[Place], dir: i64) -> Place {
    places.get(dir as usize).copied().unwrap_or(Place::Plain)
}

/// The complete folded extension, with eligibility read from the spelling.
pub(crate) fn folded_extension<'a>(seg: &Segment<'_>, row: usize, folded: &'a [u8]) -> &'a [u8] {
    let ext = crate::extension_order::extension(folded);
    if ext.is_empty() || !spelling_is_eligible(seg, row, ext) {
        return b"";
    }
    ext
}

/// Whether the extension counts, which its *spelling's* length decides. The
/// fold says so where the row's spelling is capitals at most; the spelling,
/// rebuilt from its block's start, is read for the rest.
fn spelling_is_eligible(seg: &Segment<'_>, row: usize, ext: &[u8]) -> bool {
    if seg.names.is_as_long(row) {
        return ext.len() <= 12;
    }
    let spelled = seg.names.get(row).unwrap_or_default();
    crate::extension_order::extension_is_eligible(spelled.as_bytes())
}

/// Compare complete folded extensions without allocating either one.
pub(crate) fn compare_extensions(
    a: &Segment<'_>,
    a_row: usize,
    b: &Segment<'_>,
    b_row: usize,
) -> std::cmp::Ordering {
    let a_folded = a.folded.get(a_row).unwrap_or_default();
    let b_folded = b.folded.get(b_row).unwrap_or_default();
    folded_extension(a, a_row, a_folded.as_bytes()).cmp(folded_extension(
        b,
        b_row,
        b_folded.as_bytes(),
    ))
}

/// Can `cmp value` hold for any number in `[lo, hi]`?
pub(super) fn admits(cmp: Cmp, value: i64, span: i64, lo: i64, hi: i64) -> bool {
    match cmp {
        // A dated `=` is a half-open window, not a point.
        Cmp::Eq if span > 1 => value <= hi && value.saturating_add(span) > lo,
        Cmp::Eq => lo <= value && value <= hi,
        Cmp::Lt => lo < value,
        Cmp::Le => lo <= value,
        Cmp::Gt => hi > value,
        Cmp::Ge => hi >= value,
    }
}

/// The most extensions looked for one by one in a block's names: each is a pass
/// over the block, and reading thirty-two extensions costs about five.
const EXTENSIONS_SOUGHT: usize = 4;

/// The column a query names.
fn num_field(f: scour_core::NumField) -> Field {
    use scour_core::NumField as N;
    match f {
        N::Mode => Field::Mode,
        N::Uid => Field::Uid,
        N::Gid => Field::Gid,
        N::Items => Field::Items,
        N::Disk => Field::Disk,
    }
}

/// The row's name with case set aside and marks kept: the fold itself where
/// the spelling is the fold or capitals of it, the spelling folded for the rest.
fn with_marks<'a>(seg: &Segment<'_>, row: usize, name: &'a [u8]) -> Cow<'a, [u8]> {
    if seg.names.is_as_long(row) {
        return Cow::Borrowed(name);
    }
    match seg.names.cased(row) {
        Some(cased) => Cow::Owned(cased),
        None => Cow::Borrowed(name),
    }
}

fn compile_regex(pattern: &str) -> Result<Box<regex::Regex>, scour_core::Error> {
    // A pattern that will not compile is not a query that matches everything:
    // it is a query the user has to be told about.
    regex::Regex::new(pattern)
        .map(Box::new)
        .map_err(|e| scour_core::Error::QuerySyntax {
            at: 0,
            expected: format!("a regular expression: {e}"),
        })
}

/// `exact` is the query's: a letter and the letter with a mark are different.
/// Without it only a term that carries a mark is asked of names with theirs.
/// `strict` is how a mistake is forgiven — see [`crate::near::Rule`].
pub(super) fn compile_match(
    m: &Match,
    exact: bool,
    strict: bool,
    seg: &Segment<'_>,
) -> Result<Test, scour_core::Error> {
    use scour_core::TimeField;
    let plain = |t: &str| Unaccented::of_folded(t).into_owned();
    let marked = |t: &str| exact || Unaccented::of_folded(t) != t;
    Ok(match m {
        Match::NameContains(t) if marked(t) => Test::NameHasMarked(Box::new(Spelled {
            want: Needle::new(t),
            folded: Needle::new(&plain(t)),
        })),
        Match::NameContains(t) => Test::NameHas(Needle::new(t)),
        Match::NameNear(t, edits) => match Near::new(
            &plain(t),
            *edits,
            if strict {
                crate::near::Rule::Strict
            } else {
                crate::near::Rule::WordStart
            },
        ) {
            Some(near) if *edits > 0 => Test::NameNear {
                halves: near.halves().iter().map(|h| Needle::new(h)).collect(),
                near: Box::new(near),
            },
            _ => Test::NameHas(Needle::new(&plain(t))),
        },
        Match::NameLetters(t) => Test::NameLetters(Letters::new(&plain(t))),
        // `*suffix` is the common wildcard and needs only a trailing byte slice
        // comparison over the folded name, without extension eligibility limits.
        Match::NameGlob(p) if marked(p) => Test::NameGlobMarked {
            want: p.clone(),
            folded: Wild::new(plain(p)),
        },
        Match::NameGlob(p) => match p.strip_prefix('*') {
            Some(suffix) if !suffix.contains(['*', '?']) => Test::NameEndsWith(Ending::new(suffix)),
            _ => Test::NameGlob(Wild::new(p.clone())),
        },
        // **A path is a directory and a name, and there are eight times fewer
        // directories than rows.** Building every row's path cost 1.66 s over
        // three million rows; the directory table plus a number per row, 120 ms.
        Match::PathContains(t) => Test::PathIn(PathSet::of(t, &plain(t), marked(t), seg)),
        // An extension is compared without its marks, whatever the query says.
        Match::Ext(list) => {
            let list: Vec<String> = list.iter().map(|e| plain(e)).collect();
            let few = list.len() <= EXTENSIONS_SOUGHT;
            let ends = list.iter().filter(|_| few);
            Test::Ext {
                ends: ends.map(|e| Ending::new(&format!(".{e}"))).collect(),
                list,
            }
        }
        Match::IsDir(want) => Test::Num {
            field: Field::IsDir,
            cmp: Cmp::Eq,
            value: i64::from(*want),
            span: 1,
        },
        Match::Kind(k) => Test::KindIn(k.iter().fold(0u16, |m, k| m | 1 << k.as_u8())),
        Match::Size(cmp, v) => Test::Num {
            field: Field::Size,
            cmp: *cmp,
            value: *v,
            span: 1,
        },
        Match::NameLen(cmp, v) => Test::NameLen {
            cmp: *cmp,
            value: *v,
        },
        Match::NameContainsCased(t) => Test::NameHasCased(Box::new(Spelled {
            want: Needle::new(t),
            folded: Needle::new(&Unaccented.fold(t)),
        })),
        Match::Depth(cmp, v) => Test::Depth {
            depths: PathCache::depths(seg),
            cmp: *cmp,
            value: *v,
        },
        Match::Regex(p) if marked(p) => Test::RegexMarked(compile_regex(p)?),
        Match::Regex(p) => Test::Regex(compile_regex(p)?),
        Match::Num(f, cmp, v) => Test::Num {
            field: num_field(*f),
            cmp: *cmp,
            value: *v,
            span: 1,
        },
        Match::Bits {
            field,
            mask,
            want,
            any,
        } => Test::Bits {
            field: num_field(*field),
            mask: *mask,
            want: *want,
            any: *any,
        },
        Match::Time(f, cmp, v) => Test::Num {
            field: match f {
                TimeField::Modified => Field::Mtime,
                TimeField::Created => Field::Ctime,
                TimeField::Accessed => Field::Atime,
            },
            cmp: *cmp,
            value: *v,
            // Equality on a timestamp means the calendar day it names.
            span: 86_400,
        },
        // Both resolve to a set of directory numbers, once, here — the same range
        // a subtree delete uses. `under:` matches a row whose directory is the
        // named one *or* any beneath it, but not the folder's own row.
        Match::Under(d) => {
            let scope = seg.dirs.subtree(d);
            if scope.is_empty() {
                Test::Never
            } else {
                Test::DirIn(scope)
            }
        }
        Match::ParentIs(d) => match seg.dirs.exact(d) {
            Some(id) => Test::DirIn(DirScope {
                own: Some(id),
                below: id..id,
            }),
            None => Test::Never,
        },
        Match::Own => Test::Own(PathCache::places(seg)),
        Match::ContentContains(_) => return Err(scour_core::Error::ContentNotIndexed),
        Match::InZip { .. } => Test::Never,
    })
}

/// Test one condition against one row. `name` arrives **folded**, out of the
/// second arena, so nothing here folds it again — that fold was three quarters of
/// the inner loop and now happens once, when the segment is written.
pub(super) fn evaluate(test: &Test, seg: &Segment<'_>, row: usize, name: &[u8]) -> bool {
    match test {
        Test::Never => false,
        Test::Num {
            field,
            cmp,
            value,
            span,
        } => {
            let got = seg.num(*field, row);
            match cmp {
                Cmp::Eq if *span > 1 => got >= *value && got < value.saturating_add(*span),
                c => c.holds(got, *value),
            }
        }
        Test::DirIn(scope) => scope.contains(seg.num(Field::DirId, row) as u32),
        Test::Own(places) => {
            let place = place_in(places, seg.num(Field::DirId, row));
            place != Place::Away
                && (place.enter(name).is_own()
                    // The fold sets marks aside, and a rule's names have none.
                    || (!seg.names.is_as_long(row)
                        && seg
                            .names
                            .get(row)
                            .is_some_and(|n| place.enter(n.as_bytes()).is_own())))
        }
        Test::Depth { depths, cmp, value } => {
            cmp.holds(depth_in(depths, seg.num(Field::DirId, row)), *value)
        }
        Test::NameLen { cmp, value } => {
            // Characters, not bytes: `kütüphane.pdf` is thirteen to a person
            // and fifteen to a byte counter, and the person is asking. Of the
            // spelling: `ß` folds to two letters and a combining mark to none.
            let chars = |s: &[u8]| s.iter().filter(|&&b| b & 0xC0 != 0x80).count();
            let n = if seg.names.is_as_many_letters(row) {
                chars(name)
            } else {
                seg.names
                    .get(row)
                    .map_or(chars(name), |s| chars(s.as_bytes()))
            };
            cmp.holds(n as i64, *value)
        }
        // The written spelling, compared as written. Folding is a character at
        // a time, so a name that holds it holds its fold.
        Test::NameHasCased(term) => {
            term.folded.found_in(name)
                && seg
                    .names
                    .get(row)
                    .is_some_and(|written| term.want.found_in(written.as_bytes()))
        }
        Test::Regex(re) => match std::str::from_utf8(name) {
            Ok(name) => re.is_match(name),
            Err(_) => false,
        },
        Test::RegexMarked(re) => match std::str::from_utf8(&with_marks(seg, row, name)) {
            Ok(name) => re.is_match(name),
            Err(_) => false,
        },
        Test::NameHasMarked(m) => {
            m.folded.found_in(name) && m.want.found_in(&with_marks(seg, row, name))
        }
        Test::NameGlobMarked { want, .. } => {
            match std::str::from_utf8(&with_marks(seg, row, name)) {
                Ok(name) => scour_query::glob_matches(want, name),
                Err(_) => false,
            }
        }
        Test::NameNear { near, .. } => near.found_in(name),
        Test::NameLetters(letters) => letters.found_in(name),
        Test::Bits {
            field,
            mask,
            want,
            any,
        } => {
            let got = seg.num(*field, row) & mask;
            if *any { got != 0 } else { got == *want }
        }
        Test::KindIn(mask) => {
            let k = seg.num(Field::Kind, row);
            (0..16).contains(&k) && mask & 1 << k != 0
        }
        Test::Ext { list, .. } => {
            // A directory has no extension, so `ext:` never matches one. The
            // column read only happens for a name that already looked right.
            let ext = crate::extension_order::extension(name);
            !ext.is_empty()
                && list.iter().any(|e| e.as_bytes() == ext)
                && spelling_is_eligible(seg, row, ext)
                && seg.num(Field::IsDir, row) == 0
        }
        Test::NameHas(n) => n.found_in(name),
        Test::NameEndsWith(end) => name.ends_with(end.bytes()),
        Test::NameGlob(wild) => match std::str::from_utf8(name) {
            Ok(name) => scour_query::glob_matches(&wild.pattern, name),
            Err(_) => false,
        },
        Test::PathIn(set) => {
            let dir = seg.dir_id(row) as usize;
            if set.whole.get(dir).copied().unwrap_or(false) {
                return true;
            }
            let ending = set.ending.get(dir).copied().unwrap_or(false);
            if set.marked {
                if set.in_name.is_none() && !ending {
                    return false;
                }
                let name = with_marks(seg, row, name);
                return set.in_name.as_ref().is_some_and(|n| n.found_in(&name))
                    || (ending && name.starts_with(&set.tail));
            }
            // A term with no separator in it can be in the name — the name is
            // part of the path.
            if let Some(needle) = &set.in_name
                && needle.found_in(name)
            {
                return true;
            }
            // And the term can straddle the one separator: the directory ends
            // with what precedes the term's last slash, the name begins with the
            // rest.
            ending && name.starts_with(&set.tail)
        }
    }
}
