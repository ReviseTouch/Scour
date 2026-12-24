//! The rows of a segment, in path order.
//!
//! No stored number bounds a path and the directory is front-coded, so building
//! a path key costs two reads a matching row — 31 ms of walk became 202 for a
//! page of 200 over 2,234,583 rows. Stored instead: a row number a row, as
//! wide as the segment's rows need — 23 bits for five million.

use crate::dirs::DirTable;
use crate::names::Names;
use crate::packed::Packer;

/// The rows of one segment in ascending path order: a count, then one packed
/// row number per row. Positions are the segment's own, so a merge across
/// segments still compares real paths.
#[derive(Debug, Clone, Copy)]
pub struct PathOrder<'a> {
    rows: usize,
    /// The bits of one row number: [`crate::packed::width_for`] of the count.
    width: u32,
    rows_bytes: &'a [u8],
}

impl<'a> PathOrder<'a> {
    /// Open the file, or refuse it. The length is exact — the file is written
    /// whole — while an *absent* one is [`crate::Live`]'s distinction to make.
    pub fn open(bytes: &'a [u8]) -> Option<PathOrder<'a>> {
        let rows = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
        let width = crate::packed::width_for(rows);
        if bytes.len() != 4usize.checked_add(crate::packed::len(rows, width)?)? {
            return None;
        }
        Some(PathOrder {
            rows,
            width,
            rows_bytes: &bytes[4..],
        })
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// The row whose path is `i`-th in ascending order. A row number this
    /// segment does not hold answers `None` rather than reaching a column read.
    #[inline]
    pub fn at(&self, i: usize) -> Option<u32> {
        // The last byte's spare bits are not a position.
        if i >= self.rows {
            return None;
        }
        let row = crate::packed::get(self.rows_bytes, self.width, i)?;
        ((row as usize) < self.rows).then_some(row as u32)
    }
}

/// Order a segment's rows by the path each one spells; `names` is the spelled
/// arena, NUL-terminated in row order. As a joined path, not as a pair: `-`
/// sorts before `/`, so `/a-x/b` < `/a/c` but `("/a","c")` is less.
///
/// Each directory's rows are put in order by name, and the directories gone
/// through in the order of their joined heads. All that is under a directory
/// begins with its head, so it stands together, and only between two names of
/// each directory above it.
pub fn build(dirs: &DirTable<'_>, dir_of: &[u32], names: &[u8]) -> Vec<u8> {
    let rows = dir_of.len();
    let names = Names::of(rows, names);
    let name = |row: u32| names.get(row);
    let (starts, by_dir) = by_directory(dirs.len(), dir_of, &name);

    let (heads, head_at) = dirs.join_prefixes();
    let head =
        |dir: u32| &heads[head_at[dir as usize] as usize..head_at[dir as usize + 1] as usize];
    let mut in_order: Vec<u32> = (0..dirs.len() as u32).collect();
    // Nearly there already, which a stable sort takes up.
    in_order.sort_by(|&a, &b| head(a).cmp(head(b)));

    let width = crate::packed::width_for(rows);
    let mut out = Vec::with_capacity(4 + crate::packed::len(rows, width).unwrap_or(0));
    out.extend_from_slice(&(rows as u32).to_le_bytes());
    let mut out = Packer::new(width, out);
    // The directories around where this is, each with what is left of its rows.
    let mut around: Vec<(u32, &[u32])> = Vec::new();
    for dir in in_order {
        while let Some((above, left)) = around.last_mut() {
            let Some(rest) = head(dir).strip_prefix(head(*above)) else {
                out.extend(left);
                around.pop();
                continue;
            };
            let before = left.iter().take_while(|&&row| name(row) < rest).count();
            let (now, later) = left.split_at(before);
            out.extend(now);
            *left = later;
            break;
        }
        let (from, to) = (starts[dir as usize], starts[dir as usize + 1]);
        around.push((dir, &by_dir[from as usize..to as usize]));
    }
    around.iter().rev().for_each(|(_, left)| out.extend(left));
    out.finish()
}

/// The rows of each directory, in the order of their names, and where each
/// directory's begin.
fn by_directory<'n>(
    dirs: usize,
    dir_of: &[u32],
    name: &impl Fn(u32) -> &'n [u8],
) -> (Vec<u32>, Vec<u32>) {
    // One slot ahead, so that filling a directory moves its start into place.
    let mut starts = vec![0u32; dirs + 2];
    dir_of.iter().for_each(|&dir| starts[dir as usize + 2] += 1);
    (2..starts.len()).for_each(|i| starts[i] += starts[i - 1]);
    let mut rows = vec![0u32; dir_of.len()];
    for (row, &dir) in dir_of.iter().enumerate() {
        let next = &mut starts[dir as usize + 1];
        rows[*next as usize] = row as u32;
        *next += 1;
    }
    starts.pop();
    let mut held = Vec::new();
    for ends in starts.windows(2) {
        let of_one = &mut rows[ends[0] as usize..ends[1] as usize];
        crate::keyed::sort(of_one, name, 0, &mut held, &mut |_| {});
    }
    (starts, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dirs::DirWriter;
    use crate::names::NameWriter;

    fn ordered(paths: &[&str]) -> Vec<String> {
        let mut dirs = DirWriter::new();
        let mut names = NameWriter::new();
        let mut provisional = Vec::new();
        for p in paths {
            let (parent, name) = crate::search::Segment::split_path(p);
            provisional.push(dirs.intern(parent));
            names.push(name);
        }
        let (bytes, remap) = dirs.finish();
        let dir_of: Vec<u32> = provisional.iter().map(|&p| remap[p as usize]).collect();
        let table = DirTable::open(&bytes).expect("table");
        let blob = build(&table, &dir_of, names.spelled());
        let order = PathOrder::open(&blob).expect("order");
        assert_eq!(order.rows(), paths.len());
        (0..order.rows())
            .map(|i| paths[order.at(i).expect("row") as usize].to_owned())
            .collect()
    }

    /// The order has to be the one `str::cmp` gives, on every corpus.
    fn agrees(paths: &[&str]) {
        let mut want: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        want.sort();
        assert_eq!(ordered(paths), want, "for {paths:?}");
    }

    #[test]
    fn the_order_is_the_order_strings_have() {
        agrees(&["/a/c.rs", "/b/a.rs", "/a/b.rs"]);
        agrees(&["/home/u/rapor.pdf", "/home/u/belge.txt", "/home/u/.bashrc"]);
        agrees(&["/lonely.txt", "/a/x", "/z/y"]);
    }

    /// `-` is 0x2D and `/` is 0x2F, so `/a-x/b` comes before `/a/c`.
    #[test]
    fn a_dash_in_a_folder_name_sorts_before_the_separator() {
        agrees(&["/a/c", "/a-x/b"]);
        agrees(&["/p/a-b/x", "/p/a/z", "/p/a.b/y", "/p/a0/w"]);
    }

    #[test]
    fn a_folder_and_its_children_interleave_by_name() {
        agrees(&["/a/b", "/a/b/c", "/a/a", "/a/c"]);
        agrees(&["/a/m", "/a/m/n", "/a/m0/n"]);
    }

    #[test]
    fn two_rows_at_one_path_keep_the_newer_row_first() {
        // One path under two sources; the row number makes the order total.
        let out = ordered(&["/a/x", "/a/x", "/a/w"]);
        assert_eq!(out, ["/a/w", "/a/x", "/a/x"]);
    }

    #[test]
    fn an_empty_segment_has_an_empty_order() {
        let blob = build(
            &DirTable::open(&DirWriter::new().finish().0).expect("table"),
            &[],
            b"",
        );
        let order = PathOrder::open(&blob).expect("order");
        assert!(order.is_empty());
        assert_eq!(order.at(0), None);
    }

    #[test]
    fn a_file_of_the_wrong_length_is_refused_rather_than_read() {
        let mut blob = build(
            &DirTable::open(&DirWriter::new().finish().0).expect("table"),
            &[],
            b"",
        );
        blob.push(0);
        assert!(PathOrder::open(&blob).is_none());
        assert!(PathOrder::open(&[]).is_none());
        assert!(PathOrder::open(&[9, 0, 0, 0]).is_none());
    }

    #[test]
    fn a_position_naming_a_row_the_segment_lacks_answers_nothing() {
        // Right length, wrong contents: a row number out of range must not
        // reach a column read. Three rows are two bits each: 0, 3 and 1.
        let blob = [3u8, 0, 0, 0, 0b01_11_00];
        let order = PathOrder::open(&blob).expect("order");
        assert_eq!(order.rows(), 3);
        assert_eq!(
            [order.at(0), order.at(1), order.at(2), order.at(3)],
            [Some(0), None, Some(1), None]
        );
    }
}
