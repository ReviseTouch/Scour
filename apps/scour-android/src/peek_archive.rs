//! Interactive collapsible folder-explorer tree with hierarchical selection for
//! ZIP, APK, JAR, and all archive/package formats inside Android's preview screen.

use crate::text::Words;
use crate::ui::ArchiveItem;
use crate::{archive_extract, files, model};
use scour_show::flow::{Block, Flow};
use scour_ui::archive::{Archive, Entry, Row};
use slint::ModelRc;
use std::path::Path;

pub(crate) struct ArchiveTree {
    tree: Archive,
    rows: Vec<Row>,
    cut: Option<u64>,
    pub can_extract: bool,
    pub can_preview: bool,
    pub note: String,
}

/// Whether `path` is a pure archive or ZIP-based package (`.zip`, `.apk`,
/// `.jar`, `.whl`, `.vsix`, `.crx`, `.tar`, `.7z`, `.rar`, etc.) that opens
/// directly as a folder tree rather than as a document/picture.
pub(crate) fn opens_directly(path: &Path, shape: &str) -> bool {
    if !can_open(path) {
        return false;
    }
    if let Some(f) = scour_show::extract::format_of(path) {
        let lower = path.to_string_lossy().to_ascii_lowercase();
        if matches!(f.like, "zip" | "7z" | "rar")
            || (f.like == "tar" && !lower.contains(".pkg.tar."))
        {
            return !matches!(shape, "image" | "pdf" | "video" | "audio")
                && !matches!(
                    f.ext,
                    "docx"
                        | "docm"
                        | "dotx"
                        | "dotm"
                        | "xlsx"
                        | "xlsm"
                        | "xltx"
                        | "xltm"
                        | "pptx"
                        | "pptm"
                        | "potx"
                        | "potm"
                        | "ppsx"
                        | "ppsm"
                        | "odt"
                        | "ott"
                        | "ods"
                        | "ots"
                        | "odp"
                        | "otp"
                        | "epub"
                );
        }
    }
    shape == "none"
}

/// Whether `path` can be browsed as a folder tree in `Peek`.
pub(crate) fn can_open(path: &Path) -> bool {
    scour_show::extract::opens(path) || matches!(scour_archive::format_of(path), Ok(Some(_)))
}

/// Reads an archive's entries off the UI thread: uses `scour_show::extract::entries_of`
/// first (fast central-directory / header walk without extracting), falling
/// back to `scour_archive::list`.
pub(crate) fn read_tree(path: &Path, t: &Words) -> Result<ArchiveTree, String> {
    let extractable = archive_extract::can_extract(path);
    let previewable = scour_core::path::can_preview_archive_members(&path.to_string_lossy());
    if let Ok(flow) = scour_show::extract::entries_of(path)
        && let Some(built) = from_flow(flow, extractable, previewable, t)
    {
        return Ok(built);
    }
    let members = scour_archive::list(path).map_err(|e| e.to_string())?;
    let mark = scour_ui::format::decimal_mark(if t.comma() { "tr" } else { "en" });
    let entries: Vec<Entry> = members
        .iter()
        .take(scour_show::extract::MOST_ENTRIES)
        .map(|m| Entry {
            path: m.path.clone(),
            size: if m.dir {
                String::new()
            } else {
                scour_ui::format::size(m.size, mark)
            },
            when: m.modified.map(scour_ui::format::stamp).unwrap_or_default(),
            folder: m.dir,
        })
        .collect();
    let cut = members.len() > entries.len();
    Ok(build(entries, cut, extractable, previewable, t))
}

fn from_flow(flow: Flow, extractable: bool, previewable: bool, t: &Words) -> Option<ArchiveTree> {
    let sheet = flow.blocks.into_iter().find_map(|b| match b {
        Block::Sheet(s) => Some(s),
        _ => None,
    })?;
    let entries: Vec<Entry> = sheet.rows[1.min(sheet.rows.len())..]
        .iter()
        .filter_map(|r| {
            let cell = |i: usize| r.cells.get(i).map(|c| c.text.clone());
            Some(Entry {
                path: cell(0)?,
                size: cell(1).unwrap_or_default(),
                when: cell(2).unwrap_or_default(),
                folder: r.cells.first().is_some_and(|c| c.bold),
            })
        })
        .collect();
    Some(build(entries, sheet.cut, extractable, previewable, t))
}

fn format_note(tree: &Archive, cut: Option<u64>, t: &Words) -> String {
    let mut parts = Vec::new();
    let sel = tree.selected_files();
    if sel > 0 {
        parts.push(t.with("{n} selected", &[("n", &t.grouped(sel))]));
    }
    parts.push(t.with(
        "{n} items in the archive",
        &[("n", &t.grouped(tree.files()))],
    ));
    if let Some(count) = cut {
        parts.push(t.with("only the first {n} entries", &[("n", &t.grouped(count))]));
    }
    parts.join(" · ")
}

fn build(
    entries: Vec<Entry>,
    cut_flag: bool,
    can_extract: bool,
    can_preview: bool,
    t: &Words,
) -> ArchiveTree {
    let cut = cut_flag.then_some(entries.len() as u64);
    let tree = Archive::new(&entries);
    let note = format_note(&tree, cut, t);
    let rows = tree.rows();
    ArchiveTree {
        tree,
        rows,
        cut,
        can_extract,
        can_preview,
        note,
    }
}

impl ArchiveTree {
    /// Toggles the folder at row `at`; auto-opens single-child subfolder chains.
    pub(crate) fn toggle(&mut self, at: usize) -> bool {
        let Some(row) = self.rows.get(at) else {
            return false;
        };
        if !row.may_open {
            return false;
        }
        let was_open = row.open;
        let mut key = row.key.clone();
        if !self.tree.toggle(&key) {
            return false;
        }
        self.rows = self.tree.rows();
        if !was_open {
            while let Some(pos) = self.rows.iter().position(|r| r.key == key) {
                let depth = self.rows[pos].depth;
                let kids: Vec<&Row> = self.rows[pos + 1..]
                    .iter()
                    .take_while(|r| r.depth > depth)
                    .filter(|r| r.depth == depth + 1)
                    .collect();
                if let [only] = kids[..]
                    && only.folder
                    && only.may_open
                    && !only.open
                {
                    key = only.key.clone();
                    self.tree.toggle(&key);
                    self.rows = self.tree.rows();
                } else {
                    break;
                }
            }
        }
        true
    }

    pub(crate) fn reveal_and_check(&mut self, member: &str, t: &Words) {
        if self.tree.reveal(member) {
            self.tree.toggle_check(member);
            self.rows = self.tree.rows();
            self.note = format_note(&self.tree, self.cut, t);
        }
    }

    pub(crate) fn toggle_check(&mut self, at: usize, t: &Words) -> bool {
        let Some(key) = self.rows.get(at).map(|r| r.key.clone()) else {
            return false;
        };
        if !self.tree.toggle_check(&key) {
            return false;
        }
        self.rows = self.tree.rows();
        self.note = format_note(&self.tree, self.cut, t);
        true
    }

    pub(crate) fn toggle_all(&mut self, t: &Words) {
        if self.tree.all_checked() {
            self.tree.clear_checks();
        } else {
            self.tree.select_all();
        }
        self.rows = self.tree.rows();
        self.note = format_note(&self.tree, self.cut, t);
    }

    pub(crate) fn clear_checks(&mut self, t: &Words) {
        self.tree.clear_checks();
        self.rows = self.tree.rows();
        self.note = format_note(&self.tree, self.cut, t);
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.tree.has_selection()
    }

    pub(crate) fn all_checked(&self) -> bool {
        self.tree.all_checked()
    }

    pub(crate) fn selected_targets(&self) -> Vec<String> {
        self.tree.selected_targets()
    }

    pub(crate) fn target_at(&self, at: usize) -> Option<String> {
        self.rows.get(at).map(|r| r.key.clone())
    }

    pub(crate) fn is_leaf(&self, at: usize) -> bool {
        self.rows.get(at).is_some_and(|r| !r.may_open)
    }

    pub(crate) fn items(&self, t: &Words) -> ModelRc<ArchiveItem> {
        model(
            self.rows
                .iter()
                .map(|r| {
                    let ext = Path::new(&r.label)
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    let detail = if r.folder {
                        if r.files == 0 {
                            String::new()
                        } else {
                            t.grouped(r.files)
                        }
                    } else {
                        r.size.clone()
                    };
                    ArchiveItem {
                        name: r.label.as_str().into(),
                        detail: detail.into(),
                        depth: r.depth as i32,
                        dir: r.folder,
                        open: r.open,
                        may_open: r.may_open,
                        badge: if r.folder {
                            "".into()
                        } else {
                            scour_ui::format::badge_of(&r.label).into()
                        },
                        tint: files::tint(&ext, r.folder),
                        checked: r.checked,
                        partial: r.partial,
                    }
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_child_folder_chains_expand_in_one_tap() {
        let words = Words::new("tr");
        let entries = vec![
            Entry {
                path: "classes.dex".into(),
                size: "4 MB".into(),
                when: String::new(),
                folder: false,
            },
            Entry {
                path: "res/layout/main.xml".into(),
                size: "2 KB".into(),
                when: String::new(),
                folder: false,
            },
        ];
        let mut tree = build(entries, false, true, true, &words);
        assert_eq!(tree.rows.len(), 2);
        assert_eq!(tree.rows[0].label, "res");
        assert!(tree.toggle(0), "tapping res opens res and res/layout");
        let names: Vec<_> = tree
            .rows
            .iter()
            .map(|r| (r.label.as_str(), r.depth))
            .collect();
        assert_eq!(
            names,
            [
                ("res", 0),
                ("layout", 1),
                ("main.xml", 2),
                ("classes.dex", 0)
            ]
        );
        assert!(tree.toggle_check(0, &words));
        assert!(tree.has_selection());
        assert_eq!(tree.selected_targets(), ["res"]);
    }

    #[test]
    fn zip_and_apk_open_directly_while_docx_keeps_document_view_first() {
        let dir = std::env::temp_dir().join(format!("scour-and-zip-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let empty_zip = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        let apk = dir.join("app.apk");
        let crx = dir.join("ext.crx");
        let docx = dir.join("note.docx");
        std::fs::write(&apk, empty_zip).unwrap();
        let mut crx_bytes = b"Cr24\x03\0\0\0\x04\0\0\0abcd".to_vec();
        crx_bytes.extend_from_slice(empty_zip);
        std::fs::write(&crx, &crx_bytes).unwrap();
        std::fs::write(&docx, empty_zip).unwrap();

        assert!(opens_directly(&apk, "none"));
        assert!(opens_directly(&crx, "none"));
        assert!(!opens_directly(&docx, "text"));
        assert!(can_open(&docx));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
