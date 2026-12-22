//! What a query means, once the syntax is gone. The parser lives in `scour-query`;
//! the shape it produces lives here, because the parser and every
//! [`Index`](crate::traits::Index) implementation have to agree on it.

use serde::{Deserialize, Serialize};

use super::Kind;

/// A comparison operator on a numeric or temporal field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    /// Equality. On a timestamp this means "within that calendar day", because
    /// nobody asks for a file modified at exactly one second past midnight.
    Eq,
}

impl Cmp {
    /// Does `lhs <op> rhs` hold?
    pub fn holds(self, lhs: i64, rhs: i64) -> bool {
        match self {
            Cmp::Lt => lhs < rhs,
            Cmp::Le => lhs <= rhs,
            Cmp::Gt => lhs > rhs,
            Cmp::Ge => lhs >= rhs,
            Cmp::Eq => lhs == rhs,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
            Cmp::Eq => "=",
        }
    }
}

/// Which timestamp a temporal term is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeField {
    Modified,
    Created,
    Accessed,
}

/// One condition.
// Externally tagged: `{"name_contains": "report"}`, `{"size": ["gt", 1048576]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    /// Substring of the case-folded name. The everyday case.
    NameContains(String),
    /// Wildcard pattern over the case-folded name, anchored end to end as Everything
    /// anchors it: `*.rs` matches the whole name, not a fragment of it.
    NameGlob(String),
    /// Substring of the case-folded path.
    PathContains(String),
    /// Anywhere below this directory. Not a substring test: every ancestor is its own
    /// token, `/a` does not match `/ab`, and a directory is not its own descendant.
    /// The value is compared as the filesystem stores it, not case-folded.
    Under(String),
    /// Directly inside this directory, one level down.
    ParentIs(String),
    /// Any one of these extensions, without the dot.
    Ext(Vec<String>),
    IsDir(bool),
    Size(Cmp, i64),
    /// Any one of these kinds — a list because one word names several: `kind:media`
    /// is audio or video, `kind:text` names four. See [`Kind::from_name`].
    Kind(Vec<Kind>),
    Time(TimeField, Cmp, i64),
    /// Substring of the *contents* of a document. An index built without content
    /// rejects it with [`Error::ContentNotIndexed`](crate::types::Error::ContentNotIndexed)
    /// rather than answering nothing.
    ContentContains(String),
    /// How many components the path has, counted from `/` rather than from where a
    /// walk started: `/home` is 1, `/home/u/a.rs` is 3.
    Depth(Cmp, i64),
    /// The name matches this regular expression, anchored nowhere, as `grep -E` is.
    /// Matched against the folded name, so it is case-insensitive — including for
    /// dotted and dotless i, which no `(?i)` flag gets right.
    Regex(String),
    /// How many characters the name has. Everything spells it `len:`.
    NameLen(Cmp, i64),
    /// The name contains this, **spelled exactly like this**: Everything's `case:`.
    /// Compared against the name as written, which the index keeps beside the folded one.
    NameContainsCased(String),
    /// The name contains something within this many typing mistakes of this — a
    /// letter wrong, missing, extra, or two swapped. Accents are never mistakes.
    NameNear(String, u8),
    /// The name holds these letters in this order, with anything between them:
    /// `scrgui` is in `scour-gui`.
    NameLetters(String),
    /// A stored number compared to a value: `uid:1000`, `gid:>100`.
    Num(NumField, Cmp, i64),
    /// A stored number masked and compared, covering `find`'s three forms: `perm:644`
    /// is mask `0o7777` want `0o644`; `perm:-200` is mask and want `0o200`; `perm:/222`
    /// is mask `0o222` with `any`. `type:l` is mask `0o170000` want `0o120000`.
    Bits {
        field: NumField,
        mask: i64,
        want: i64,
        /// `mask & value != 0` rather than `mask & value == want`.
        any: bool,
    },
    /// Somebody's own, rather than the system's or a program's: [`crate::is_own`].
    Own,
    /// Include entries inside real `.zip` archives; when `only` is true, skip disk rows.
    InZip {
        only: bool,
    },
}

/// A column a query can ask a number about. Not every column: `DirId` is an
/// implementation detail and `Source` is not something the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumField {
    Mode,
    Uid,
    Gid,
    /// Children, for a directory. `-1` where it was never counted.
    Items,
    /// Blocks on disk, which is not the size for a sparse or compressed file.
    Disk,
}

/// Alternatives that are OR-ed together. `bool` is negation, per alternative.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Group {
    pub alts: Vec<(bool, Match)>,
}

/// A whole query: groups AND-ed together.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ast {
    pub groups: Vec<Group>,
    /// A letter and the same letter with a mark are different letters: `sirket`
    /// does not find `şirket`. Off, only a term typed with a mark is that strict.
    #[serde(default)]
    pub exact_accents: bool,
    /// A misspelling is forgiven only past a word's first four letters, so a
    /// longer word never finds more than a shorter one. Off, anywhere in a
    /// match that begins where a word of the name begins.
    #[serde(default)]
    pub strict_typos: bool,
    /// The query asks of the whole machine, whatever it is otherwise narrowed to.
    #[serde(default)]
    pub everywhere: bool,
}

/// How many typing mistakes a term of this length is forgiven: none up to four
/// characters, where a mistake is another word; one up to ten; then two.
pub fn mistakes_allowed(term: &str) -> u8 {
    match term.chars().count() {
        0..=4 => 0,
        5..=10 => 1,
        11..=64 => 2,
        // The verifier is one machine word wide.
        _ => 0,
    }
}

impl Ast {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Visit every `Match` in the tree, negated or not.
    pub fn matches(&self) -> impl Iterator<Item = &Match> {
        self.groups
            .iter()
            .flat_map(|g| g.alts.iter().map(|(_, m)| m))
    }

    /// The same query with every plain name term forgiven its typing mistakes;
    /// `None` when no term is long enough to be, or all already are.
    pub fn forgiving(&self) -> Option<Ast> {
        let mut out = self.clone();
        let mut changed = false;
        for (negated, m) in out.groups.iter_mut().flat_map(|g| g.alts.iter_mut()) {
            if let (false, Match::NameContains(t)) = (*negated, &*m) {
                let edits = mistakes_allowed(t);
                if edits > 0 {
                    *m = Match::NameNear(t.clone(), edits);
                    changed = true;
                }
            }
        }
        changed.then_some(out)
    }

    /// Does this query ask about document contents?
    pub fn needs_content(&self) -> bool {
        self.matches()
            .any(|m| matches!(m, Match::ContentContains(_)))
    }

    /// Whether the query positively opts into searching real `.zip` members (`Some(only)`).
    pub fn in_zip_mode(&self) -> Option<bool> {
        let mut found = None;
        for (negated, m) in self.groups.iter().flat_map(|g| &g.alts) {
            if let (false, Match::InZip { only }) = (*negated, m) {
                found = Some(found.unwrap_or(false) || *only);
            }
        }
        found
    }

    /// The query for the disk half of a `zip:` search, with positive `InZip` arms removed.
    pub fn without_in_zip(&self) -> Ast {
        let groups = self
            .groups
            .iter()
            .filter_map(|g| {
                let alts: Vec<(bool, Match)> = g
                    .alts
                    .iter()
                    .filter(|(neg, m)| !(!*neg && matches!(m, Match::InZip { .. })))
                    .cloned()
                    .collect();
                (!alts.is_empty()).then_some(Group { alts })
            })
            .collect();
        Ast {
            groups,
            exact_accents: self.exact_accents,
            strict_typos: self.strict_typos,
            everywhere: self.everywhere,
        }
    }

    /// Whether the query says itself whose files it is about, so that a choice
    /// made for every query is not to be added: by name, or by a folder of the
    /// system's to look in.
    pub fn says_whose(&self) -> bool {
        let the_systems = |dir: &str| crate::Place::of(dir).is_the_systems();
        self.everywhere
            || self.matches().any(|m| matches!(m, Match::Own))
            || self
                .groups
                .iter()
                .flat_map(|g| &g.alts)
                .any(|(not, m)| match m {
                    Match::Under(dir) | Match::ParentIs(dir) => !not && the_systems(dir),
                    Match::PathContains(t) => !not && t.starts_with('/') && the_systems(t),
                    _ => false,
                })
    }

    /// The same query of somebody's own files, or of all the others.
    pub fn whose(mut self, own: bool) -> Ast {
        self.groups.push(Group {
            alts: vec![(!own, Match::Own)],
        });
        self
    }

    /// The plain positive name terms, at least `min_chars` characters long: a negated
    /// term, or one of several alternatives, narrows nothing and is not offered.
    pub fn narrowing_terms(&self, min_chars: usize) -> Vec<&str> {
        self.groups
            .iter()
            .filter(|g| g.alts.len() == 1)
            .filter_map(|g| match &g.alts[0] {
                (false, Match::NameContains(t)) if t.chars().count() >= min_chars => {
                    Some(t.as_str())
                }
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ast(alts: Vec<Vec<(bool, Match)>>) -> Ast {
        Ast {
            groups: alts.into_iter().map(|alts| Group { alts }).collect(),
            ..Ast::default()
        }
    }

    #[test]
    fn narrowing_terms_are_plain_positive_and_long_enough() {
        let q = ast(vec![
            vec![(false, Match::NameContains("report".into()))],
            vec![(true, Match::NameContains("tmp".into()))], // negated
            vec![(false, Match::NameContains("ab".into()))], // too short
            vec![
                (false, Match::NameContains("one".into())),
                (false, Match::NameContains("two".into())),
            ], // alternatives
            vec![(false, Match::Ext(vec!["pdf".into()]))],
        ]);
        assert_eq!(q.narrowing_terms(3), vec!["report"]);
    }

    #[test]
    fn only_a_plain_positive_term_long_enough_is_forgiven() {
        let q = ast(vec![
            vec![(false, Match::NameContains("raporr".into()))],
            vec![(true, Match::NameContains("taslak".into()))],
            vec![(false, Match::NameContains("abcd".into()))],
            vec![(false, Match::NameContains("muhasebeci".into()))],
            vec![(false, Match::Ext(vec!["pdf".into()]))],
        ]);
        let f = q.forgiving().expect("two terms are long enough");
        assert_eq!(f.groups[0].alts[0].1, Match::NameNear("raporr".into(), 1));
        assert_eq!(
            f.groups[3].alts[0].1,
            Match::NameNear("muhasebeci".into(), 1)
        );
        assert_eq!(f.groups[1], q.groups[1]);
        assert_eq!(f.groups[2], q.groups[2]);
        assert_eq!(f.forgiving(), None);
        assert_eq!(
            ast(vec![vec![(false, Match::NameContains("ab".into()))]]).forgiving(),
            None
        );
    }

    #[test]
    fn content_is_detected_anywhere_in_the_tree() {
        assert!(!ast(vec![vec![(false, Match::IsDir(true))]]).needs_content());
        assert!(
            ast(vec![
                vec![(false, Match::IsDir(false))],
                vec![(true, Match::ContentContains("secret".into()))],
            ])
            .needs_content()
        );
    }

    #[test]
    fn comparison_semantics() {
        assert!(Cmp::Ge.holds(5, 5));
        assert!(!Cmp::Gt.holds(5, 5));
        assert_eq!(Cmp::Le.symbol(), "<=");
    }

    #[test]
    fn in_zip_mode_tracks_positive_opt_in_only() {
        assert_eq!(
            ast(vec![vec![(false, Match::IsDir(false))]]).in_zip_mode(),
            None
        );
        assert_eq!(
            ast(vec![vec![(true, Match::InZip { only: false })]]).in_zip_mode(),
            None
        );
        let q = ast(vec![
            vec![(false, Match::InZip { only: false })],
            vec![(false, Match::NameContains("fatura".into()))],
        ]);
        assert_eq!(q.in_zip_mode(), Some(false));
        assert_eq!(q.without_in_zip().groups.len(), 1);
        let strict = ast(vec![
            vec![(false, Match::InZip { only: false })],
            vec![(false, Match::InZip { only: true })],
        ]);
        assert_eq!(strict.in_zip_mode(), Some(true));
    }
}
