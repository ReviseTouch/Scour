//! What stands beside a folder's weight in every face: which of its folders
//! the index left out, and the disk it is on. The words are here so three
//! faces say one thing; the catalogue translates them.

/// Under a report's folders, when a rule keeps some of them out of the index.
pub const MISSING_SAID: &str = "Not weighed, a rule leaves them out: {names}";
/// In place of it, when the folder weighed is itself kept out.
pub const NOT_HELD_SAID: &str =
    "This folder is not in the index (rule: {rule}), so its size is not known here.";
pub const OUTSIDE_SAID: &str = "This folder is outside what is indexed.";
/// Beside a folder's weight in the preview, which has room for a clause.
pub const PEEK_MISSING_SAID: &str = "not counted: {names}";
/// A disk, after its root and filesystem.
pub const DISK_SAID: &str = "{size}, {free} free, {n}% full";
/// When the folder's blocks come to more than the disk has given up.
pub const SHARED_SAID: &str =
    "“On disk” is counted before compression there, so it can be more than the disk holds.";

/// How many left-out folders are named before the rest are counted.
pub const NAMED: usize = 6;

/// The left-out folders as a clause: each by its path under `scope`, the
/// first [`NAMED`] of them, then how many more.
pub fn names<'a>(scope: &str, paths: impl IntoIterator<Item = &'a str>) -> String {
    let scope = scope.trim_end_matches('/');
    let all: Vec<&str> = paths
        .into_iter()
        .map(|p| {
            // With no scope a path is said whole: there is nothing it is under.
            Some(scope)
                .filter(|s| !s.is_empty())
                .and_then(|s| p.strip_prefix(s))
                .and_then(|rest| rest.strip_prefix('/'))
                .filter(|rest| !rest.is_empty())
                .unwrap_or(p)
        })
        .collect();
    let mut said = all[..all.len().min(NAMED)].join(", ");
    if all.len() > NAMED {
        said.push_str(&format!(" +{}", all.len() - NAMED));
    }
    said
}

/// Which of these roots is the disk `path` is on: the longest one above it,
/// so `/mnt/depo/x` is on `/mnt/depo` and not on `/`.
pub fn disk_of(path: &str, roots: &[&str]) -> Option<usize> {
    let plain = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_owned();
    let path = plain(path);
    roots
        .iter()
        .map(|r| plain(r))
        .enumerate()
        .filter(|(_, r)| {
            r.is_empty()
                || path == *r
                || path
                    .strip_prefix(r.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|(_, r)| r.len())
        .map(|(i, _)| i)
}

/// The disks a weight under `path` is on: the one holding it first, then
/// every indexed one mounted inside it. `roots` is each root with whether its
/// disk is indexed.
pub fn disks_for(path: &str, roots: &[(&str, bool)]) -> Vec<usize> {
    let plain = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_owned();
    let path = plain(path);
    let all: Vec<&str> = roots.iter().map(|r| r.0).collect();
    let holder = disk_of(&path, &all);
    let inside = roots.iter().enumerate().filter(|(i, (root, indexed))| {
        let root = plain(root);
        *indexed
            && Some(*i) != holder
            && root.len() > path.len()
            && (path.is_empty()
                || root
                    .strip_prefix(path.as_str())
                    .is_some_and(|r| r.starts_with('/')))
    });
    holder.into_iter().chain(inside.map(|(i, _)| i)).collect()
}

/// Whether each of `roots` has something indexed on it: the disk as a whole,
/// or one of the indexed `folders` lying on it. A disk with only a folder
/// of it indexed still holds part of a weight summed over its mount point.
pub fn holding(roots: &[(&str, bool)], folders: &[&str]) -> Vec<bool> {
    let all: Vec<&str> = roots.iter().map(|r| r.0).collect();
    let mut held: Vec<bool> = roots.iter().map(|r| r.1).collect();
    for f in folders {
        if let Some(i) = disk_of(f, &all) {
            held[i] = true;
        }
    }
    held
}

/// One place a disk is mounted, as a face holds it.
#[derive(Debug, Clone, Copy)]
pub struct DiskAt<'a> {
    pub root: &'a str,
    pub fs: &'a str,
    /// Zero when it was not asked, as for a network share.
    pub size: u64,
    pub free: u64,
    pub indexed: bool,
}

/// Under a folder's weight: the disk it is on and how full that is, a line a
/// disk when another is mounted inside. `on_disk` is the folder's blocks,
/// which on a disk that shares them can come to more than it has given up.
pub fn disks_said(
    path: &str,
    disks: &[DiskAt],
    on_disk: u64,
    say: &dyn Fn(&str) -> String,
    bytes: &dyn Fn(u64) -> String,
) -> Vec<String> {
    let flat: Vec<(&str, bool)> = disks.iter().map(|d| (d.root, d.indexed)).collect();
    let on = disks_for(path, &flat);
    let mut lines: Vec<String> = on
        .iter()
        .map(|i| {
            let d = disks[*i];
            let mut line = format!("{} · {}", d.root, d.fs);
            if d.size > 0 {
                line.push_str(" · ");
                line.push_str(
                    &say(DISK_SAID)
                        .replace("{size}", &bytes(d.size))
                        .replace("{free}", &bytes(d.free))
                        .replace("{n}", &full(d.size, d.free).to_string()),
                );
            }
            line
        })
        .collect();
    if let [only] = on[..] {
        let d = disks[only];
        if d.size > 0 && shares_blocks(d.fs) && on_disk > d.size.saturating_sub(d.free) {
            lines.push(say(SHARED_SAID));
        }
    }
    lines
}

/// What the index holds of a folder, as `coverage` answers it.
#[derive(Debug, Clone, Copy)]
pub struct Held<'a> {
    /// Inside an indexed root, or above at least one.
    pub reached: bool,
    /// The rule keeping the folder itself out, when one does and nothing of
    /// it is kept.
    pub rule: Option<&'a str>,
    /// The folders in it a rule keeps out.
    pub inside: &'a [&'a str],
}

/// Under a folder's children: what the weight above is without. Empty when
/// it is without nothing.
pub fn missing_said(path: &str, held: Held, say: &dyn Fn(&str) -> String) -> String {
    if !held.reached {
        return say(OUTSIDE_SAID);
    }
    if let Some(rule) = held.rule {
        return say(NOT_HELD_SAID).replace("{rule}", rule);
    }
    if held.inside.is_empty() {
        return String::new();
    }
    say(MISSING_SAID).replace("{names}", &names(path, held.inside.iter().copied()))
}

/// How full, rounded down: 99.6% full is not yet 100%.
pub fn full(size: u64, free: u64) -> u64 {
    (u128::from(size.saturating_sub(free)) * 100 / u128::from(size.max(1))) as u64
}

/// A filesystem whose blocks are not one file's alone — compressed, or shared
/// by copies and snapshots — so that `st_blocks` summed is too much.
pub fn shares_blocks(fs: &str) -> bool {
    ["btrfs", "zfs", "bcachefs", "xfs", "apfs"]
        .iter()
        .any(|s| fs.eq_ignore_ascii_case(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_out_folder_is_named_by_its_path_under_the_one_weighed() {
        assert_eq!(
            names("/home/u/", ["/home/u/.cache", "/home/u/p/target"]),
            ".cache, p/target"
        );
        assert_eq!(names("/home/u", ["/home/user/x"]), "/home/user/x");
        assert_eq!(names("", ["/home/u/.cache"]), "/home/u/.cache");
        assert_eq!(names("/a", std::iter::empty()), "");
    }

    #[test]
    fn a_long_list_is_cut_and_counted() {
        let paths: Vec<String> = (0..NAMED + 3).map(|i| format!("/a/{i}")).collect();
        let said = names("/a", paths.iter().map(String::as_str));
        assert_eq!(said, "0, 1, 2, 3, 4, 5 +3");
    }

    #[test]
    fn a_folder_is_on_the_disk_with_the_longest_root_above_it() {
        let roots = ["/", "/mnt/depo"];
        assert_eq!(disk_of("/home/u", &roots), Some(0));
        assert_eq!(disk_of("/mnt/depo/x", &roots), Some(1));
        assert_eq!(disk_of("/mnt/depot", &roots), Some(0), "whole components");
        assert_eq!(
            disk_of("", &roots),
            Some(0),
            "everything starts at the root"
        );
        assert_eq!(disk_of("D:/x", &["C:\\", "D:\\"]), Some(1));
        assert_eq!(
            disk_of("", &["C:\\", "D:\\"]),
            None,
            "no letter holds them all"
        );
    }

    #[test]
    fn a_weight_over_a_mount_point_is_on_both_disks() {
        let roots = [("/", true), ("/mnt/depo", true), ("/mnt/usb", false)];
        assert_eq!(disks_for("/home/u", &roots), [0]);
        assert_eq!(
            disks_for("/mnt", &roots),
            [0, 1],
            "the unindexed one adds nothing"
        );
        assert_eq!(disks_for("", &roots), [0, 1]);
        assert_eq!(disks_for("/mnt/depo/x", &roots), [1]);
        assert_eq!(disks_for("", &[("C:\\", true), ("D:\\", true)]), [0, 1]);
    }

    #[test]
    fn a_disk_with_one_folder_indexed_holds_part_of_the_weight() {
        let roots = [("/", false), ("/mnt/depo", false), ("/mnt/usb", false)];
        let held = holding(&roots, &["/mnt/depo/PROJELER/x", "/var/tmp/t"]);
        assert_eq!(held, [true, true, false]);
        let flat: Vec<(&str, bool)> = roots.iter().zip(&held).map(|(r, h)| (r.0, *h)).collect();
        assert_eq!(disks_for("", &flat), [0, 1]);
        assert_eq!(holding(&roots, &[]), [false, false, false]);
    }

    #[test]
    fn nearly_full_is_not_yet_full() {
        assert_eq!(full(1000, 4), 99);
        assert_eq!(full(0, 0), 0);
        assert!(shares_blocks("btrfs") && !shares_blocks("ntfs3"));
    }
}
