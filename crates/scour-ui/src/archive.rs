//! What an archive holds, as a folder tree in the preview: the entries the
//! service lists for it (`Request::Flow` with `archive`), each folder opened
//! in place and drawn with the rail's folder tree's lines (`crate::tree`). A
//! zip seldom names its folders: they are made from the paths under them.
//!
//! Pure: a face hands over the listing's rows ([`Archive::new`]), draws
//! [`Archive::rows`], and passes on presses and keys. The page has a copy of
//! it in `131-archive.js`, held to this by a test.

use std::collections::{BTreeSet, HashMap};

use crate::tree::Key;

/// One entry as the listing gives it: its path in the archive, its size and
/// date written out, and whether it is a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: String,
    pub when: String,
    pub folder: bool,
}

/// One line of the tree, drawn as it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its path in the archive: which line this is.
    pub key: String,
    pub label: String,
    pub depth: u32,
    pub folder: bool,
    pub open: bool,
    /// A folder with something in it.
    pub may_open: bool,
    /// A file's size, written out; empty for a folder.
    pub size: String,
    /// A folder's files, at any depth; zero for a file.
    pub files: u64,
    pub when: String,
    /// Where the keys are, and what was pressed last.
    pub cursor: bool,
    /// Selected for extraction (every descendant selected when a folder).
    pub checked: bool,
    /// Some, not all, descendants of this folder are selected.
    pub partial: bool,
}

#[derive(Debug, Clone, Default)]
struct Node {
    name: String,
    path: String,
    folder: bool,
    size: String,
    when: String,
    kids: Vec<usize>,
    files: u64,
}

/// The tree, and which of its folders are open.
#[derive(Debug, Clone, Default)]
pub struct Archive {
    /// The archive itself first, then each entry after its folder.
    nodes: Vec<Node>,
    by_path: HashMap<String, usize>,
    open: BTreeSet<String>,
    checked: BTreeSet<usize>,
    pub cursor: Option<String>,
}

impl Archive {
    /// The tree of `entries`, its folders in order and named first. One
    /// folder alone at the top, as a project's zip often is, stands open.
    pub fn new(entries: &[Entry]) -> Archive {
        let mut nodes = vec![Node {
            folder: true,
            ..Node::default()
        }];
        let mut at: HashMap<String, usize> = HashMap::new();
        for e in entries {
            let parts: Vec<&str> = e
                .path
                .split(['/', '\\'])
                .filter(|p| !p.is_empty() && *p != ".")
                .collect();
            let mut parent = 0;
            let mut path = String::new();
            for (i, part) in parts.iter().enumerate() {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(part);
                let last = i + 1 == parts.len();
                let n = match at.get(&path) {
                    Some(&n) => n,
                    None => {
                        nodes.push(Node {
                            name: (*part).to_owned(),
                            path: path.clone(),
                            ..Node::default()
                        });
                        let n = nodes.len() - 1;
                        nodes[parent].kids.push(n);
                        at.insert(path.clone(), n);
                        n
                    }
                };
                let node = &mut nodes[n];
                if last {
                    node.folder |= e.folder;
                    if !e.folder {
                        node.size.clone_from(&e.size);
                    }
                    node.when.clone_from(&e.when);
                } else {
                    node.folder = true;
                }
                parent = n;
            }
        }
        // A node's folders and files come after it: counted from the end.
        for n in (0..nodes.len()).rev() {
            nodes[n].files = if nodes[n].folder {
                nodes[n].kids.iter().map(|&k| nodes[k].files).sum()
            } else {
                1
            };
        }
        for n in 0..nodes.len() {
            let mut kids = std::mem::take(&mut nodes[n].kids);
            kids.sort_by(|&a, &b| order(&nodes[a], &nodes[b]));
            nodes[n].kids = kids;
        }
        let mut open = BTreeSet::new();
        if let [only] = nodes[0].kids[..]
            && nodes[only].folder
        {
            open.insert(nodes[only].path.clone());
        }
        Archive {
            nodes,
            by_path: at,
            open,
            checked: BTreeSet::new(),
            cursor: None,
        }
    }

    /// Files in it, at any depth.
    pub fn files(&self) -> u64 {
        self.nodes[0].files
    }

    /// The lines open folders show, in order.
    pub fn rows(&self) -> Vec<Row> {
        let tallies = (!self.checked.is_empty()).then(|| self.tallies());
        let mut out = Vec::new();
        self.push(0, 0, tallies.as_deref(), &mut out);
        out
    }

    fn tallies(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0, 0); self.nodes.len()];
        for n in (0..self.nodes.len()).rev() {
            let kids = &self.nodes[n].kids;
            out[n] = if kids.is_empty() {
                (usize::from(self.checked.contains(&n)), 1)
            } else {
                kids.iter().fold((0, 0), |(h, t), &k| {
                    let (kh, kt) = out[k];
                    (h + kh, t + kt)
                })
            };
        }
        out
    }

    fn push(
        &self,
        n: usize,
        depth: u32,
        tallies: Option<&[(usize, usize)]>,
        out: &mut Vec<Row>,
    ) {
        for &k in &self.nodes[n].kids {
            let node = &self.nodes[k];
            let open = node.folder && self.open.contains(&node.path);
            let (hit, total) = tallies.map_or((0, 0), |t| t[k]);
            let checked = total > 0 && hit == total;
            let partial = hit > 0 && hit < total;
            out.push(Row {
                key: node.path.clone(),
                label: node.name.clone(),
                depth,
                folder: node.folder,
                open,
                may_open: node.folder && !node.kids.is_empty(),
                size: node.size.clone(),
                files: if node.folder { node.files } else { 0 },
                when: node.when.clone(),
                cursor: self.cursor.as_deref() == Some(node.path.as_str()),
                checked,
                partial,
            });
            if open {
                self.push(k, depth + 1, tallies, out);
            }
        }
    }

    fn collect_leaves(&self, n: usize, out: &mut Vec<usize>) {
        let kids = &self.nodes[n].kids;
        if kids.is_empty() {
            out.push(n);
            return;
        }
        for &k in kids {
            self.collect_leaves(k, out);
        }
    }

    /// Toggle checkbox state on a file or folder (selecting/clearing its subtree).
    pub fn toggle_check(&mut self, key: &str) -> bool {
        let Some(&n) = self.by_path.get(key) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        let mut leaves = Vec::new();
        self.collect_leaves(n, &mut leaves);
        let all_on = !leaves.is_empty() && leaves.iter().all(|l| self.checked.contains(l));
        if all_on {
            for l in leaves {
                self.checked.remove(&l);
            }
        } else {
            for l in leaves {
                self.checked.insert(l);
            }
        }
        true
    }

    pub fn select_all(&mut self) {
        self.checked.clear();
        let mut leaves = Vec::new();
        for &k in &self.nodes[0].kids {
            self.collect_leaves(k, &mut leaves);
        }
        self.checked.extend(leaves);
    }

    pub fn clear_checks(&mut self) {
        self.checked.clear();
    }

    pub fn selected_files(&self) -> u64 {
        self.checked.iter().map(|&n| self.nodes[n].files).sum()
    }

    pub fn has_selection(&self) -> bool {
        !self.checked.is_empty()
    }

    pub fn all_checked(&self) -> bool {
        if self.checked.is_empty() {
            return false;
        }
        let (hit, total) = self.tallies()[0];
        total > 0 && hit == total
    }

    /// Minimal set of selected folder/file archive paths covering the selection.
    pub fn selected_targets(&self) -> Vec<String> {
        if self.checked.is_empty() {
            return Vec::new();
        }
        let tallies = self.tallies();
        let mut out = Vec::new();
        self.push_targets(0, &tallies, &mut out);
        out
    }

    fn push_targets(&self, n: usize, tallies: &[(usize, usize)], out: &mut Vec<String>) {
        for &k in &self.nodes[n].kids {
            let (hit, total) = tallies[k];
            if total > 0 && hit == total {
                out.push(self.nodes[k].path.clone());
            } else if hit > 0 {
                self.push_targets(k, tallies, out);
            }
        }
    }

    /// A folder opened or closed; false for anything else.
    pub fn toggle(&mut self, key: &str) -> bool {
        let folder = self
            .by_path
            .get(key)
            .is_some_and(|&n| self.nodes[n].folder && !self.nodes[n].kids.is_empty());
        if folder && !self.open.remove(key) {
            self.open.insert(key.to_owned());
        }
        folder
    }

    /// A press on a line: the cursor to it, and a folder opened or closed.
    pub fn press(&mut self, key: &str) {
        self.cursor = Some(key.to_owned());
        self.toggle(key);
    }

    /// Open every ancestor folder of `key` and place the cursor on it.
    pub fn reveal(&mut self, key: &str) -> bool {
        let key = key.trim_matches(['/', '\\']);
        if key.is_empty() || !self.by_path.contains_key(key) {
            return false;
        }
        let mut prefix = String::new();
        for part in key.split('/') {
            if !prefix.is_empty() {
                if self
                    .by_path
                    .get(&prefix)
                    .is_some_and(|&n| self.nodes[n].folder)
                {
                    self.open.insert(prefix.clone());
                }
                prefix.push('/');
            }
            prefix.push_str(part);
        }
        self.cursor = Some(key.to_owned());
        true
    }

    /// A key, as the rail's tree answers it (`tree::Tree::key`): true when a
    /// folder opened or closed.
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
}

/// Folders first, then by name as a person reads it.
fn order(a: &Node, b: &Node) -> std::cmp::Ordering {
    b.folder
        .cmp(&a.folder)
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.name.cmp(&b.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(path: &str, size: &str, folder: bool) -> Entry {
        Entry {
            path: path.into(),
            size: size.into(),
            when: "2026-12-06 10:00".into(),
            folder,
        }
    }

    fn labels(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                format!(
                    "{}{}{}",
                    "  ".repeat(r.depth as usize),
                    r.label,
                    if r.folder { "/" } else { "" }
                )
            })
            .collect()
    }

    /// A document's zip: files at the top, folders it never names.
    fn docx() -> Vec<Entry> {
        vec![
            e("[Content_Types].xml", "1 KB", false),
            e("_rels/.rels", "590 B", false),
            e("word/document.xml", "12 KB", false),
            e("word/_rels/document.xml.rels", "1 KB", false),
            e("word/media/image1.png", "40 KB", false),
            e("docProps/core.xml", "700 B", false),
        ]
    }

    #[test]
    fn folders_unnamed_are_made_and_stand_first() {
        let a = Archive::new(&docx());
        assert_eq!(
            labels(&a.rows()),
            ["_rels/", "docProps/", "word/", "[Content_Types].xml"]
        );
        assert_eq!(a.files(), 6);
        let word = &a.rows()[2];
        assert_eq!(
            (word.files, word.may_open, word.size.as_str()),
            (3, true, "")
        );
    }

    #[test]
    fn a_folder_opens_in_place_and_closes() {
        let mut a = Archive::new(&docx());
        a.press("word");
        assert_eq!(a.cursor.as_deref(), Some("word"));
        assert_eq!(
            labels(&a.rows()),
            [
                "_rels/",
                "docProps/",
                "word/",
                "  _rels/",
                "  media/",
                "  document.xml",
                "[Content_Types].xml"
            ]
        );
        assert!(a.toggle("word/media"));
        assert_eq!(a.rows()[5].label, "image1.png");
        assert_eq!(a.rows()[5].size, "40 KB");
        assert!(a.toggle("word"));
        assert_eq!(a.rows().len(), 4);
        assert!(!a.toggle("[Content_Types].xml"), "a file opens nothing");
    }

    #[test]
    fn one_folder_alone_at_the_top_stands_open() {
        let a = Archive::new(&[
            e("project/", "", true),
            e("project/src/main.rs", "3 KB", false),
            e("project/README.md", "1 KB", false),
        ]);
        assert_eq!(labels(&a.rows()), ["project/", "  src/", "  README.md"]);
    }

    #[test]
    fn keys_walk_open_and_close() {
        let mut a = Archive::new(&docx());
        let rows = a.rows();
        a.key(&rows, Key::Down);
        assert_eq!(a.cursor.as_deref(), Some("_rels"));
        a.key(&rows, Key::Last);
        a.key(&rows, Key::Up);
        assert_eq!(a.cursor.as_deref(), Some("word"));
        assert!(a.key(&rows, Key::Right));
        let rows = a.rows();
        assert!(!a.key(&rows, Key::Right));
        assert_eq!(a.cursor.as_deref(), Some("word/_rels"));
        a.key(&rows, Key::Left);
        assert_eq!(a.cursor.as_deref(), Some("word"));
        assert!(a.key(&rows, Key::Left));
        assert_eq!(a.rows().len(), 4);
    }

    #[test]
    fn odd_paths_are_folded_in() {
        let a = Archive::new(&[
            e("./a\\b.txt", "1 B", false),
            e("a/", "", true),
            e("a/b.txt", "2 B", false),
            e("", "", false),
        ]);
        assert_eq!(labels(&a.rows()), ["a/", "  b.txt"]);
        assert_eq!(a.rows()[1].size, "2 B", "the later entry of the same path");
    }

    #[test]
    fn hierarchical_checkboxes_compress_subtrees_and_mark_partial_folders() {
        let mut a = Archive::new(&docx());
        assert!(!a.has_selection());
        assert!(a.toggle_check("word"));
        assert_eq!(a.selected_files(), 3);
        assert_eq!(a.selected_targets(), ["word"]);
        let word_row = &a.rows()[2];
        assert!(word_row.checked && !word_row.partial);

        // Uncheck one child inside `word`: folder becomes partial, remaining children stay selected.
        assert!(a.toggle_check("word/document.xml"));
        assert_eq!(a.selected_files(), 2);
        let word_row = &a.rows()[2];
        assert!(!word_row.checked && word_row.partial);
        assert_eq!(a.selected_targets(), ["word/_rels", "word/media"]);

        a.select_all();
        assert!(a.all_checked());
        assert_eq!(a.selected_files(), 6);
        a.clear_checks();
        assert!(!a.has_selection());
    }
}
