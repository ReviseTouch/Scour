//! The folder tree the rail shows instead of its filters: home and every disk
//! something is indexed on at the top, each folder opened in place. A press
//! writes the folder into the query's place group, as the place lens does, so
//! the tree and the Location capsule are one thing seen twice.
//!
//! Pure, like the rest of this crate: a face asks the service what this says
//! is wanted ([`Tree::wanted`], [`Tree::to_weigh`]), hands back the answers
//! ([`Tree::heard`], [`Tree::weighed`]) and draws [`Tree::rows`]. The page
//! has a copy of it in `058-tree.js`, held to this by a test.

use std::collections::{BTreeSet, HashMap};

use crate::disks::{Tile, lies_under};
use crate::lens::{Pick, Scope, place_exclude, place_toggle, quoted_path, reads, without_places};
use crate::path::untrailed;

/// A place at the tree's top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Top {
    /// Full, without a trailing `/` but for a disk's own root (`/`, `C:/`).
    pub path: String,
    pub label: String,
    /// `home`, or the disk's kind.
    pub icon: &'static str,
    /// What stands under it when its own folder is not indexed: the source
    /// roots on the disk. Empty when its folders are listed.
    pub roots: Vec<String>,
}

/// A folder inside another, as a listing answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kid {
    pub path: String,
    pub name: String,
    /// Every file below it, at any depth.
    pub files: u64,
}

/// One line of the tree, drawn as it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Which line this is: one folder can stand under two tops, home and the
    /// disk it is on, and each is opened on its own.
    pub key: String,
    pub path: String,
    pub label: String,
    pub depth: u32,
    /// `home`, a disk's kind, or `folder`.
    pub icon: &'static str,
    pub open: bool,
    /// Worth the open mark: not yet listed, or listed with folders in it.
    pub may_open: bool,
    /// The files under it the query finds, its place terms left out; every
    /// file under it when the query says nothing else. `None` while asked.
    pub count: Option<u64>,
    /// In the query's place group.
    pub held: bool,
    /// Left out by a `!under:` of its own.
    pub out: bool,
    /// Where the keys are.
    pub cursor: bool,
}

/// How a press changes the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A click: this folder and no other; on the only one held, none.
    Only,
    /// Ctrl: this one too; on one already held, that one out.
    Also,
    /// Alt: write or take away its `!under:`.
    Out,
}

/// A key the tree answers while it has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    /// Open; on an open folder, its first child.
    Right,
    /// Close; on a closed one, its parent.
    Left,
    First,
    Last,
}

/// The tops: home when anything indexed holds it, then each disk something
/// is indexed on, in the tiles' order.
pub fn tops(tiles: &[Tile], home: &str) -> Vec<Top> {
    let mut out = Vec::new();
    let home = untrailed(home);
    let holds_home = !home.is_empty()
        && tiles.iter().any(|t| {
            t.choosable()
                && (t.whole && lies_under(home, &t.root)
                    || t.roots.iter().any(|r| lies_under(home, r)))
        });
    if holds_home {
        out.push(Top {
            path: home.to_string(),
            label: home.rsplit('/').next().unwrap_or(home).to_string(),
            icon: "home",
            roots: Vec::new(),
        });
    }
    for t in tiles.iter().filter(|t| t.choosable()) {
        out.push(Top {
            path: t.root.clone(),
            label: t.name.clone(),
            icon: t.kind,
            roots: if t.whole { Vec::new() } else { t.roots.clone() },
        });
    }
    out
}

/// The folder a path is in: `/` and a drive's root are their own.
pub fn parent_of(path: &str) -> String {
    let t = untrailed(path);
    match t.rfind('/') {
        None => path.to_string(),
        Some(0) => "/".to_string(),
        // `C:/Users`: the drive's root keeps its `/`.
        Some(i) if t[..i].ends_with(':') => t[..=i].to_string(),
        Some(i) => t[..i].to_string(),
    }
}

/// The search that lists the folders directly inside `path`.
pub fn listing(path: &str) -> String {
    format!("parent:{} folder:", quoted_path(path))
}

/// The query with `path` written in or out, and the caret after it.
pub fn press(text: &str, home: &str, path: &str, how: How) -> (String, usize) {
    match how {
        How::Only => place_toggle(text, home, path, Pick::Only),
        How::Also => place_toggle(text, home, path, Pick::Also),
        How::Out => place_exclude(text, home, path),
    }
}

/// What the tree counts by: the query less its places, unless that reads
/// files — a count is never worth opening them.
pub fn counted_by(text: &str) -> String {
    let rest = without_places(text);
    if reads(&rest) {
        String::new()
    } else {
        rest.trim().to_string()
    }
}

/// What each side of the rail's switch has written into the query, as the
/// badges on it say: the filters' kinds and sizes, then the tree's places,
/// `!under:` among them. What a side holds is seen while the other is shown.
pub fn switch_counts(text: &str) -> (usize, usize) {
    let filters = crate::lens::terms(text)
        .iter()
        .filter(|t| matches!(t.field, Some("kind" | "size" | "empty")))
        .count();
    let s = crate::lens::scope(text, "");
    (filters, s.within.len() + s.outside.len())
}

/// A line's key: its top, then its path.
fn key_of(top: usize, path: &str) -> String {
    format!("{top}\u{1f}{path}")
}

/// The open lines, what was heard about their folders, and where the keys are.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    /// By [`Row::key`].
    open: BTreeSet<String>,
    /// Listings by the folder listed, sorted as drawn.
    listed: HashMap<String, Vec<Kid>>,
    /// Listings asked for and not yet heard, so none is asked twice.
    asked: BTreeSet<String>,
    /// Every file under a folder, as its parent's listing said.
    files: HashMap<String, u64>,
    /// Files the query finds under a folder, for `found_for`.
    found: HashMap<String, u64>,
    found_for: String,
    /// Folders weighed for `found_for`: a child missing from the answer holds
    /// nothing it finds.
    weighed: BTreeSet<String>,
    weigh_asked: BTreeSet<String>,
    /// The places the tree last opened its way to, so it opens again only when
    /// the query's places change, not every time somebody closes one.
    revealed: Vec<String>,
    /// The key of the line the keys are on.
    pub cursor: Option<String>,
}

impl Tree {
    pub fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    /// Open or close a line by its key; true when it is now open.
    pub fn toggle(&mut self, key: &str) -> bool {
        if self.open.remove(key) {
            false
        } else {
            self.open.insert(key.to_string());
            true
        }
    }

    /// A listing of `parent` came back. The folder listed is left out of its
    /// own listing — `/` holds a row `/` — but its count is kept.
    pub fn heard(&mut self, parent: &str, kids: Vec<Kid>) {
        self.asked.remove(parent);
        let mut mine: Vec<Kid> = Vec::with_capacity(kids.len());
        for k in kids {
            self.files.insert(k.path.clone(), k.files);
            if untrailed(&k.path) != untrailed(parent) {
                mine.push(k);
            }
        }
        // Hidden folders after the rest, then by name as a person reads it.
        mine.sort_by(|a, b| {
            let key = |k: &Kid| (k.name.starts_with('.'), k.name.to_lowercase());
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        });
        self.listed.insert(parent.to_string(), mine);
    }

    /// A count for `counted` came back: `own` under `path`, and each child
    /// folder's. A child the answer leaves out holds nothing it finds.
    pub fn weighed(&mut self, counted: &str, path: &str, own: u64, children: &[(String, u64)]) {
        if counted != self.found_for {
            return;
        }
        self.weigh_asked.remove(path);
        self.weighed.insert(path.to_string());
        self.found.insert(path.to_string(), own);
        for (child, n) in children {
            self.found.insert(child.clone(), *n);
        }
    }

    /// The listings wanted and not yet asked for, marked asked: every open
    /// folder's, and the folder above each top and disk root, whose listing
    /// counts it. A listing that never came is asked again by [`Tree::forget`].
    pub fn wanted(&mut self, tops: &[Top]) -> Vec<String> {
        let mut want: Vec<String> = Vec::new();
        for top in tops {
            want.push(parent_of(&top.path));
            want.extend(top.roots.iter().map(|r| parent_of(r)));
        }
        for row in self.rows(tops, &Scope::default(), "") {
            let lists_roots = row.depth == 0
                && tops
                    .iter()
                    .any(|t| t.path == row.path && !t.roots.is_empty());
            if row.open && !lists_roots {
                want.push(row.path);
            }
        }
        let mut out: Vec<String> = Vec::new();
        for p in want {
            if !self.listed.contains_key(&p) && !self.asked.contains(&p) && !out.contains(&p) {
                out.push(p);
            }
        }
        self.asked.extend(out.iter().cloned());
        out
    }

    /// The folders to count for `counted`, marked asked: every top, every
    /// open folder, and the roots shown under an open disk. Nothing when the
    /// query says nothing but places: the listings' counts answer that.
    pub fn to_weigh(&mut self, tops: &[Top], counted: &str) -> Vec<String> {
        if counted != self.found_for {
            self.found_for = counted.to_string();
            self.found.clear();
            self.weighed.clear();
            self.weigh_asked.clear();
        }
        if counted.is_empty() {
            return Vec::new();
        }
        let mut want: Vec<String> = tops.iter().map(|t| t.path.clone()).collect();
        for row in self.rows(tops, &Scope::default(), counted) {
            if row.open || (row.depth == 1 && self.root_of_disk(tops, &row)) {
                want.push(row.path);
            }
        }
        let mut out: Vec<String> = Vec::new();
        for p in want {
            if !self.weighed.contains(&p) && !self.weigh_asked.contains(&p) && !out.contains(&p) {
                out.push(p);
            }
        }
        self.weigh_asked.extend(out.iter().cloned());
        out
    }

    /// Forget what was asked and never answered, so it is asked again: the
    /// service went away, or the answers were dropped.
    pub fn forget(&mut self) {
        self.asked.clear();
        self.weigh_asked.clear();
    }

    /// Open the way to every place the query names, when those have changed
    /// since the last time: the top it lies under and each folder between.
    pub fn reveal(&mut self, tops: &[Top], scope: &Scope) {
        let mut places: Vec<String> = scope
            .within
            .iter()
            .chain(&scope.outside)
            .map(|h| h.path.clone())
            .collect();
        places.sort();
        // Nothing to open the way through yet — the disks are still being
        // asked — so nothing is marked done: it is tried again when they come.
        if places == self.revealed || tops.is_empty() {
            return;
        }
        self.revealed = places.clone();
        for place in &places {
            // The deepest top or disk root it lies under; of two as deep, the
            // first, so home comes before the disk it is on.
            let Some((_, (ti, base, is_root))) = tops
                .iter()
                .enumerate()
                .flat_map(|(ti, t)| {
                    std::iter::once((ti, t.path.clone(), false))
                        .chain(t.roots.iter().map(move |r| (ti, r.clone(), true)))
                })
                .filter(|(_, base, _)| lies_under(place, base))
                .enumerate()
                .min_by_key(|(i, (_, base, _))| (std::cmp::Reverse(untrailed(base).len()), *i))
            else {
                continue;
            };
            let key = |p: &str| key_of(ti, p);
            self.open.insert(key(&tops[ti].path));
            if is_root && untrailed(place) != untrailed(&base) {
                self.open.insert(key(&base));
            }
            let mut at = parent_of(place);
            while lies_under(&at, &base) && untrailed(&at) != untrailed(&base) {
                self.open.insert(key(&at));
                let up = parent_of(&at);
                if up == at {
                    break;
                }
                at = up;
            }
            self.cursor = Some(key(place));
        }
    }

    /// The tree as drawn, top to bottom.
    pub fn rows(&self, tops: &[Top], scope: &Scope, counted: &str) -> Vec<Row> {
        let mut out = Vec::new();
        for (ti, top) in tops.iter().enumerate() {
            let lists = top.roots.is_empty();
            self.push(
                &mut out, scope, counted, ti, &top.path, &top.label, top.icon, 0, lists,
            );
            if !self.is_open(&key_of(ti, &top.path)) {
                continue;
            }
            if lists {
                self.push_kids(&mut out, scope, counted, ti, &top.path, 1);
                continue;
            }
            for r in &top.roots {
                let label = r.strip_prefix(untrailed(&top.path)).unwrap_or(r);
                let label = label.trim_start_matches('/');
                let label = if label.is_empty() { r.as_str() } else { label };
                self.push(&mut out, scope, counted, ti, r, label, "folder", 1, true);
                if self.is_open(&key_of(ti, r)) {
                    self.push_kids(&mut out, scope, counted, ti, r, 2);
                }
            }
        }
        out
    }

    /// Where the keys go from the cursor; true when the tree changed shape.
    pub fn key(&mut self, rows: &[Row], key: Key) -> bool {
        if rows.is_empty() {
            return false;
        }
        let at = self
            .cursor
            .as_ref()
            .and_then(|c| rows.iter().position(|r| &r.key == c));
        let go = |i: usize| Some(rows[i].key.clone());
        match (key, at) {
            (Key::First, _) | (Key::Down | Key::Up | Key::Right | Key::Left, None) => {
                self.cursor = go(0);
                false
            }
            (Key::Last, _) => {
                self.cursor = go(rows.len() - 1);
                false
            }
            (Key::Down, Some(i)) => {
                self.cursor = go((i + 1).min(rows.len() - 1));
                false
            }
            (Key::Up, Some(i)) => {
                self.cursor = go(i.saturating_sub(1));
                false
            }
            (Key::Right, Some(i)) => {
                let r = &rows[i];
                if r.open {
                    if rows.get(i + 1).is_some_and(|n| n.depth > r.depth) {
                        self.cursor = go(i + 1);
                    }
                    false
                } else if r.may_open {
                    self.open.insert(r.key.clone());
                    true
                } else {
                    false
                }
            }
            (Key::Left, Some(i)) => {
                let r = &rows[i];
                if r.open {
                    self.open.remove(&r.key);
                    true
                } else {
                    if let Some(up) = rows[..i].iter().rposition(|p| p.depth < r.depth) {
                        self.cursor = go(up);
                    }
                    false
                }
            }
        }
    }

    /// A root standing under a disk whose own folder is not indexed.
    fn root_of_disk(&self, tops: &[Top], row: &Row) -> bool {
        tops.iter().any(|t| t.roots.contains(&row.path))
    }

    fn push_kids(
        &self,
        out: &mut Vec<Row>,
        scope: &Scope,
        counted: &str,
        ti: usize,
        path: &str,
        depth: u32,
    ) {
        let Some(kids) = self.listed.get(path) else {
            return;
        };
        for k in kids {
            self.push(
                out, scope, counted, ti, &k.path, &k.name, "folder", depth, true,
            );
            if self.is_open(&key_of(ti, &k.path)) {
                self.push_kids(out, scope, counted, ti, &k.path, depth + 1);
            }
        }
    }

    /// One line. `lists`: opening it lists its folders, rather than showing
    /// a disk's roots, so a listing found empty takes its mark away.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &self,
        out: &mut Vec<Row>,
        scope: &Scope,
        counted: &str,
        ti: usize,
        path: &str,
        label: &str,
        icon: &'static str,
        depth: u32,
        lists: bool,
    ) {
        let count = if counted.is_empty() {
            self.files.get(path).copied()
        } else if counted != self.found_for {
            None
        } else {
            self.found.get(path).copied().or_else(|| {
                // A child its weighed parent's answer left out holds none.
                self.weighed.contains(&parent_of(path)).then_some(0)
            })
        };
        let key = key_of(ti, path);
        let may_open = !lists || self.listed.get(path).is_none_or(|k| !k.is_empty());
        let p = untrailed(path);
        out.push(Row {
            open: may_open && self.is_open(&key),
            cursor: self.cursor.as_deref() == Some(key.as_str()),
            key,
            path: path.to_string(),
            label: label.to_string(),
            depth,
            icon,
            may_open,
            count,
            held: scope.within.iter().any(|h| h.path == p),
            out: scope.outside.iter().any(|h| h.path == p),
        });
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
