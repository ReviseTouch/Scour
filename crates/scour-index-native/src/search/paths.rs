//! The keys of a walk by path, made for as few of its rows as can be.

use super::*;
use crate::dirs::DirTable;
use crate::spelling::Reader;
use std::ops::Range;

/// A path is a string to build, but a directory's number says how it sorts: the
/// table is in the order of their paths. So most rows are refused by that.
pub(super) struct Paths {
    /// The directories whose rows all come after the page.
    beyond: Range<u32>,
    /// Those among them that have rows which may not.
    but: Vec<u32>,
    /// The directory last read, which is often the next one's too.
    dir: Option<(u32, String)>,
    names: Reader,
    /// The key of the row in hand, refilled rather than made anew.
    key: SortValue,
}

impl Paths {
    pub(super) fn new() -> Paths {
        Paths {
            beyond: 0..0,
            but: Vec::new(),
            dir: None,
            names: Reader::default(),
            key: SortValue::Text(Vec::new()),
        }
    }

    /// Whether no row of this directory reaches the page.
    #[inline]
    pub(super) fn beyond(&self, dir: u32) -> bool {
        self.beyond.contains(&dir) && !self.but.contains(&dir)
    }

    /// The page ends on this path from now on.
    ///
    /// What is in a directory sorts after it, so a directory after `last` has
    /// nothing before it. One before `last` has nothing after it, except where
    /// `last` begins as the directory does: there the `/` its rows go on with is
    /// what is compared.
    pub(super) fn end_at(&mut self, dirs: &DirTable<'_>, last: &str, descending: bool) {
        let at = dirs.lower_bound(last);
        if !descending {
            self.beyond = at..dirs.len() as u32;
            return;
        }
        self.beyond = 0..at;
        let ends = last.bytes().enumerate().filter(|&(_, b)| b <= b'/');
        let begun = ends.map(|(end, _)| &last[..end]).chain(["", "/"]);
        self.but = begun.filter_map(|dir| dirs.exact(dir)).collect();
    }

    /// A row's path, as the merge compares it.
    pub(super) fn key(&mut self, seg: &Segment<'_>, row: usize, dir: u32) -> &SortValue {
        if self.dir.as_ref().is_none_or(|(last, _)| *last != dir) {
            self.dir = Some((dir, seg.dirs.get(dir).unwrap_or_default()));
        }
        let mut path = match std::mem::replace(&mut self.key, SortValue::Num(0)) {
            SortValue::Text(path) => path,
            _ => Vec::new(),
        };
        path.clear();
        let dir = self.dir.as_ref().map_or("", |(_, path)| path);
        join(&mut path, dir, self.names.at(&seg.names, row));
        self.key = SortValue::Text(path);
        &self.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dirs::DirWriter;

    /// A directory is passed over only when no row in it could be on the page,
    /// among ones that begin alike and go on with what sorts before a `/`.
    #[test]
    fn a_directory_passed_over_has_no_row_before_the_page_ends() {
        let dirs = [
            "", "/", "/a", "/a b", "/a b/c", "/a-", "/a-b", "/a-b/c", "/a.d", "/a/b", "/a/b-c",
            "/a/b/c", "/a0", "/ab", "/ab/c", "/b", "/ş", "/ş/a",
        ];
        let mut writer = DirWriter::new();
        dirs.iter().for_each(|dir| {
            writer.intern(dir);
        });
        let (blob, _) = writer.finish();
        let table = DirTable::open(&blob).expect("a table");
        let sorted: Vec<String> = (0..dirs.len() as u32)
            .filter_map(|id| table.get(id))
            .collect();
        let path = |dir: &str, name: &str| {
            let mut path = Vec::new();
            join(&mut path, dir, name);
            String::from_utf8(path).expect("a path")
        };
        let names = [" ", "-", "a", "b", "b-c", "c", "z", "ş"];
        let mut passed = 0;
        for (last, descending) in sorted
            .iter()
            .flat_map(|dir| names.map(|name| path(dir, name)))
            .flat_map(|last| [(last.clone(), false), (last, true)])
        {
            let mut paths = Paths::new();
            paths.end_at(&table, &last, descending);
            for (id, dir) in sorted.iter().enumerate() {
                if !paths.beyond(id as u32) {
                    continue;
                }
                passed += 1;
                for name in names {
                    let row = path(dir, name);
                    let after = if descending { row < last } else { row > last };
                    assert!(after, "{row:?} and {last:?}, descending: {descending}");
                }
            }
        }
        assert!(passed > 1_000, "{passed}");
    }
}
