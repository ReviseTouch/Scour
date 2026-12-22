//! What the index holds of a folder: the other half of what the folder weighs.

use super::*;
use scour_core::{Coverage, under};

impl Engine {
    /// How much of this folder is indexed, and which folders in it the rules keep
    /// out. It asks the disk — a `stat` a rule — so it is a question of its own:
    /// `usage` is put at every keystroke and never leaves memory.
    pub fn coverage(&self, path: &str) -> Coverage {
        let opts = self.shared.scan();
        let path = scour_core::path::split_archive_member(path).map_or(path, |(a, _)| a);
        let path = path.trim_end_matches('/');
        let mut names = opts.exclude_dirs.clone();
        names.sort_unstable();
        names.dedup();
        if let Some(owner) = self.owner_of(path) {
            let mut inside = self.left_out_of(owner, &opts, path);
            let scope = inside
                .iter()
                .position(|l| l.path == path)
                .map(|i| inside.remove(i));
            return Coverage {
                held: true,
                roots: Vec::new(),
                scope,
                inside,
                names,
            };
        }
        let mut roots = Vec::new();
        let mut inside = Vec::new();
        for (i, source) in self.shared.sources.iter().enumerate() {
            for root in source.describe().roots {
                let root = root.trim_end_matches('/');
                if under(root, path) {
                    inside.extend(self.left_out_of(i, &opts, root));
                    roots.push(root.to_owned());
                }
            }
        }
        roots.sort_unstable();
        if roots.is_empty() {
            names.clear();
        }
        Coverage {
            held: false,
            roots,
            scope: None,
            inside,
            names,
        }
    }

    /// One source's answer, without the roots nested in it: those are another
    /// source's to hold, not a gap.
    fn left_out_of(
        &self,
        source: usize,
        opts: &ScanOptions,
        path: &str,
    ) -> Vec<scour_core::LeftOut> {
        let mut found = self.shared.sources[source].left_out(opts, path);
        found.retain(|l| self.owner_of(&l.path) == Some(source));
        found
    }
}
