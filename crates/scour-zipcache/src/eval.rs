//! Pre-compiled [`Ast`] evaluator over [`CachedZip`] arena members, plus total
//! [`Hit`] ordering matching the native index's tie-breaking rule.

use std::cmp::Ordering;

use scour_core::path::join_archive_member;
use scour_core::text::{DefaultFolder, Folder, Unaccented};
use scour_core::{
    Ast, Cmp, EntryId, Error, Hit, Kind, Match, Meta, NumField, SortKey, TimeField, ext_of,
    mistakes_allowed,
};
use scour_query::glob_matches;

use crate::cache::{CachedZip, Member, ZipFile};

/// Compiled query predicates ready to test millions of cached ZIP members.
#[derive(Debug)]
pub struct MemberEval {
    groups: Vec<Vec<(bool, Pred)>>,
    strict_typos: bool,
}

#[derive(Debug)]
enum Pred {
    Always,
    Own,
    NameSub {
        needle: String,
        marked: bool,
    },
    NameGlob {
        pat: String,
        marked: bool,
    },
    PathSub {
        needle: String,
        marked: bool,
    },
    Under(String),
    ParentIs(String),
    Ext(Vec<String>),
    IsDir(bool),
    Size(Cmp, i64),
    Kind(u16),
    Time(TimeField, Cmp, i64),
    Depth(Cmp, i64),
    Regex {
        re: regex::Regex,
        marked: bool,
    },
    NameLen(Cmp, i64),
    NameCased(String),
    NameNear {
        bare: String,
        edits: usize,
    },
    NameLetters(String),
    Num(NumField, Cmp, i64),
    Bits {
        field: NumField,
        mask: i64,
        want: i64,
        any: bool,
    },
}

impl MemberEval {
    pub fn compile(ast: &Ast) -> Result<Self, Error> {
        let exact = ast.exact_accents;
        let marked = |t: &str| exact || Unaccented::of_folded(t) != t;
        let plain = |t: &str| Unaccented::of_folded(t).into_owned();
        let mut groups = Vec::with_capacity(ast.groups.len());
        for g in &ast.groups {
            let mut alts = Vec::with_capacity(g.alts.len());
            for (neg, m) in &g.alts {
                let p = match m {
                    Match::InZip { .. } | Match::ContentContains(_) => Pred::Always,
                    Match::NameContains(t) => Pred::NameSub {
                        marked: marked(t),
                        needle: if marked(t) { t.clone() } else { plain(t) },
                    },
                    Match::NameGlob(p) => Pred::NameGlob {
                        marked: marked(p),
                        pat: if marked(p) { p.clone() } else { plain(p) },
                    },
                    Match::PathContains(t) => Pred::PathSub {
                        marked: marked(t),
                        needle: if marked(t) { t.clone() } else { plain(t) },
                    },
                    Match::Own => Pred::Own,
                    Match::Under(d) => Pred::Under(d.trim_end_matches('/').to_owned()),
                    Match::ParentIs(d) => Pred::ParentIs(d.trim_end_matches('/').to_owned()),
                    Match::Ext(list) => Pred::Ext(list.iter().map(|e| plain(e)).collect()),
                    Match::IsDir(want) => Pred::IsDir(*want),
                    Match::Size(c, v) => Pred::Size(*c, *v),
                    Match::Kind(ks) => {
                        Pred::Kind(ks.iter().fold(0u16, |acc, k| acc | (1u16 << k.as_u8())))
                    }
                    Match::Time(f, c, v) => Pred::Time(*f, *c, *v),
                    Match::Depth(c, v) => Pred::Depth(*c, *v),
                    Match::Regex(p) => {
                        let m = marked(p);
                        let pat = if m { p.clone() } else { plain(p) };
                        let re = regex::Regex::new(&pat).map_err(|e| Error::QuerySyntax {
                            at: 0,
                            expected: format!("a regular expression: {e}"),
                        })?;
                        Pred::Regex { re, marked: m }
                    }
                    Match::NameLen(c, v) => Pred::NameLen(*c, *v),
                    Match::NameContainsCased(t) => Pred::NameCased(t.clone()),
                    Match::NameNear(t, e) => Pred::NameNear {
                        bare: plain(t),
                        edits: usize::from(*e),
                    },
                    Match::NameLetters(t) => Pred::NameLetters(plain(t)),
                    Match::Num(f, c, v) => Pred::Num(*f, *c, *v),
                    Match::Bits {
                        field,
                        mask,
                        want,
                        any,
                    } => Pred::Bits {
                        field: *field,
                        mask: *mask,
                        want: *want,
                        any: *any,
                    },
                };
                alts.push((*neg, p));
            }
            groups.push(alts);
        }
        Ok(Self {
            groups,
            strict_typos: ast.strict_typos,
        })
    }

    /// Test one member inside `zip_file` and build a [`Hit`] when it matches.
    pub fn test(&self, zf: &ZipFile, cz: &CachedZip, m: &Member) -> Option<Hit> {
        let mut full_path: Option<String> = None;
        for alts in &self.groups {
            let ok = alts
                .iter()
                .any(|(neg, p)| self.matches_pred(p, zf, cz, m, &mut full_path) != *neg);
            if !ok {
                return None;
            }
        }
        let path = full_path.unwrap_or_else(|| join_archive_member(&zf.path, cz.inner_path(m)));
        let mode = if m.is_dir { 0o040755 } else { 0o100644 };
        Some(Hit {
            id: EntryId::path_hash(zf.source, &path),
            path,
            is_dir: m.is_dir,
            kind: m.kind,
            twins: 0,
            meta: Meta {
                size: if m.is_dir { 0 } else { m.uncomp_size as i64 },
                mtime: m.mtime,
                ctime: m.mtime,
                atime: m.mtime,
                mode,
                disk: if m.is_dir { 0 } else { m.comp_size as i64 },
                items: -1,
                links: 1,
                ..Meta::UNKNOWN
            },
            under: None,
            found: Vec::new(),
        })
    }

    fn matches_pred(
        &self,
        pred: &Pred,
        zf: &ZipFile,
        cz: &CachedZip,
        m: &Member,
        full_path: &mut Option<String>,
    ) -> bool {
        let ensure_path = |slot: &mut Option<String>| -> String {
            slot.get_or_insert_with(|| join_archive_member(&zf.path, cz.inner_path(m)))
                .clone()
        };
        match pred {
            Pred::Always => true,
            Pred::IsDir(w) => m.is_dir == *w,
            Pred::Kind(mask) => (mask & (1u16 << m.kind.as_u8())) != 0,
            Pred::Size(cmp, v) => cmp.holds(if m.is_dir { 0 } else { m.uncomp_size as i64 }, *v),
            Pred::Time(_f, cmp, v) => match cmp {
                Cmp::Eq => m.mtime >= *v && m.mtime < v.saturating_add(86_400),
                c => c.holds(m.mtime, *v),
            },
            Pred::Ext(exts) => {
                !m.is_dir && {
                    let ext = ext_of(cz.name(m));
                    !ext.is_empty() && exts.iter().any(|w| w == &ext)
                }
            }
            Pred::NameSub { needle, marked } => {
                let target = if *marked {
                    cz.folded_name(m)
                } else {
                    cz.bare_name(m)
                };
                target.contains(needle.as_str())
            }
            Pred::NameGlob { pat, marked } => {
                let target = if *marked {
                    cz.folded_name(m)
                } else {
                    cz.bare_name(m)
                };
                glob_matches(pat, target)
            }
            Pred::NameCased(want) => cz.name(m).contains(want.as_str()),
            Pred::NameLen(cmp, v) => cmp.holds(cz.name(m).chars().count() as i64, *v),
            Pred::NameLetters(want) => {
                let mut chars = cz.bare_name(m).chars();
                want.chars().all(|w| chars.any(|c| c == w))
            }
            Pred::NameNear { bare, edits } => {
                near(bare, cz.bare_name(m), *edits, self.strict_typos)
            }
            Pred::Regex { re, marked } => {
                let target = if *marked {
                    cz.folded_name(m)
                } else {
                    cz.bare_name(m)
                };
                re.is_match(target)
            }
            Pred::PathSub { needle, marked } => {
                let p = ensure_path(full_path);
                if *marked {
                    DefaultFolder.fold(&p).contains(needle.as_str())
                } else {
                    Unaccented.fold(&p).contains(needle.as_str())
                }
            }
            Pred::Under(d) => {
                let p = ensure_path(full_path);
                p.len() > d.len()
                    && p.starts_with(d.as_str())
                    && (d.is_empty() || matches!(p.as_bytes().get(d.len()), Some(b'/' | b'!')))
            }
            Pred::Own => scour_core::is_own(&ensure_path(full_path)),
            Pred::ParentIs(d) => {
                let p = ensure_path(full_path);
                let parent = p
                    .rsplit_once('/')
                    .map_or("", |(a, _)| a.trim_end_matches('!'));
                parent == d || (d.is_empty() && parent == "/")
            }
            Pred::Depth(cmp, v) => {
                let p = ensure_path(full_path);
                let slashes = p.bytes().filter(|&b| b == b'/').count() as i64;
                cmp.holds(slashes, *v)
            }
            Pred::Num(f, cmp, v) => cmp.holds(num_of(m, *f), *v),
            Pred::Bits {
                field,
                mask,
                want,
                any,
            } => {
                let got = num_of(m, *field) & *mask;
                if *any { got != 0 } else { got == *want }
            }
        }
    }
}

fn num_of(m: &Member, f: NumField) -> i64 {
    match f {
        NumField::Mode => {
            if m.is_dir {
                0o040755
            } else {
                0o100644
            }
        }
        NumField::Uid | NumField::Gid => 0,
        NumField::Items => -1,
        NumField::Disk => {
            if m.is_dir {
                0
            } else {
                m.comp_size as i64
            }
        }
    }
}

/// Compare two [`Hit`] rows in the requested sort order with deterministic tie-breakers.
pub fn compare_hits(a: &Hit, b: &Hit, sort: SortKey, descending: bool) -> Ordering {
    let ord = match sort {
        SortKey::Relevance | SortKey::Modified => a.meta.mtime.cmp(&b.meta.mtime),
        SortKey::Name => Unaccented.fold(a.name()).cmp(&Unaccented.fold(b.name())),
        SortKey::Path => a.path.cmp(&b.path),
        SortKey::Ext => {
            let ea = if a.is_dir {
                String::new()
            } else {
                ext_of(a.name())
            };
            let eb = if b.is_dir {
                String::new()
            } else {
                ext_of(b.name())
            };
            ea.cmp(&eb)
        }
        SortKey::Size => a.meta.size.cmp(&b.meta.size),
        SortKey::Created => a.meta.ctime.cmp(&b.meta.ctime),
        SortKey::Accessed => a.meta.atime.cmp(&b.meta.atime),
        SortKey::Kind => kind_rank(a.kind).cmp(&kind_rank(b.kind)),
        SortKey::Mode => a.meta.mode.cmp(&b.meta.mode),
        SortKey::Uid => a.meta.uid.cmp(&b.meta.uid),
        SortKey::Gid => a.meta.gid.cmp(&b.meta.gid),
        SortKey::Disk => a.meta.disk.cmp(&b.meta.disk),
    };
    let ord = if sort == SortKey::Relevance || descending {
        ord.reverse()
    } else {
        ord
    };
    ord.then_with(|| b.meta.mtime.cmp(&a.meta.mtime))
        .then_with(|| a.path.cmp(&b.path))
}

fn kind_rank(k: Kind) -> u8 {
    k.as_u8()
}

fn near(term: &str, name: &str, edits: usize, strict: bool) -> bool {
    if name.contains(term) {
        return true;
    }
    if edits == 0 {
        return false;
    }
    const NONE: usize = usize::MAX / 2;
    let t: Vec<char> = term.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let allowed = |i: usize| {
        if strict {
            let pfx: String = t[..i].iter().collect();
            edits.min(usize::from(mistakes_allowed(&pfx)))
        } else {
            edits
        }
    };
    let mut prev2 = vec![NONE; n.len() + 1];
    let mut prev = vec![NONE; n.len() + 1];
    for (j, cell) in prev.iter_mut().take(n.len()).enumerate() {
        let c = n[j];
        let start = c.is_alphanumeric()
            && j.checked_sub(1)
                .is_none_or(|p| !n[p].is_alphanumeric() || n[p].is_numeric() != c.is_numeric());
        if start {
            *cell = 0;
        }
    }
    let mut cur = vec![NONE; n.len() + 1];
    for i in 1..=t.len() {
        cur[0] = prev[0].saturating_add(1);
        let cap = allowed(i);
        for j in 1..=n.len() {
            let cost = usize::from(t[i - 1] != n[j - 1]);
            let mut best = prev[j]
                .saturating_add(1)
                .min(cur[j - 1].saturating_add(1))
                .min(prev[j - 1].saturating_add(cost));
            if i > 1
                && j > 1
                && t[i - 1] == n[j - 2]
                && t[i - 2] == n[j - 1]
                && prev2[j - 2].saturating_add(1) <= allowed(i - 1)
            {
                best = best.min(prev2[j - 2] + 1);
            }
            cur[j] = if best <= cap { best } else { NONE };
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev.iter().any(|&c| c < NONE)
}
