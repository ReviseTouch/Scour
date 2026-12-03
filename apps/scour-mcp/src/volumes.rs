//! Which disks an answer about a folder is about, and how full each is: the
//! half of "what is eating my disk" an index cannot weigh.

use humansize::{BINARY, format_size};
use scour_core::{DirUsage, under};
use scour_proto::Disk;

/// How many disks mounted inside a folder are weighed apart before the rest
/// are left in the sum. Each is one more question to the service.
pub const APART: usize = 8;

/// Filesystems whose blocks are not a file's alone: compressed, or shared
/// between copies and snapshots. `st_blocks` summed over them is too much.
const SHARED: &[&str] = &["btrfs", "zfs", "bcachefs", "xfs", "apfs"];

/// One place a disk is mounted that the folder asked about touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<'a> {
    pub disk: &'a Disk,
    /// Where, as the index writes paths: `/`-separated, no trailing one.
    pub root: String,
    /// The disk the folder itself is on, rather than one mounted inside it.
    pub holds: bool,
}

/// The disk `path` is on — the one with the longest root above it — and then
/// every disk mounted inside it, outermost first. Empty `path` is everything.
pub fn parts<'a>(path: &str, disks: &'a [Disk]) -> Vec<Part<'a>> {
    let path = plain(path);
    let all = || {
        disks
            .iter()
            .flat_map(|d| d.volume.roots.iter().map(move |r| (d, plain(r))))
    };
    let mut out: Vec<Part> = all()
        .filter(|(_, root)| under(&path, root))
        .max_by_key(|(_, root)| root.len())
        .map(|(disk, root)| Part {
            disk,
            root,
            holds: true,
        })
        .into_iter()
        .collect();
    let mut inside: Vec<Part> = all()
        .filter(|(_, root)| root.len() > path.len() && under(root, &path))
        .map(|(disk, root)| Part {
            disk,
            root,
            holds: false,
        })
        .collect();
    inside.sort_by(|a, b| a.root.cmp(&b.root));
    out.extend(inside);
    out
}

/// A root or a path as the index writes one.
fn plain(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// What each part weighs by itself: its own total less the disks mounted
/// inside it. `weighed` is each part's whole subtree, in the parts' order,
/// the first being the folder asked about.
pub fn own(parts: &[Part], weighed: &[DirUsage]) -> Vec<(u64, u64)> {
    let n = parts.len().min(weighed.len());
    // Is part `j` mounted somewhere inside part `i`? Everything is inside the
    // folder asked about, whose disk is the one part that holds.
    let inside = |j: usize, i: usize| {
        j != i && !parts[j].holds && (parts[i].holds || under(&parts[j].root, &parts[i].root))
    };
    (0..n)
        .map(|i| {
            // Only the nearest: a disk two mounts down is in its parent's total.
            let nearest =
                |j: &usize| inside(*j, i) && !(0..n).any(|k| inside(k, i) && inside(*j, k));
            let (bytes, disk) = (0..n).filter(nearest).fold((0u64, 0u64), |(b, d), j| {
                (b + weighed[j].bytes, d + weighed[j].disk)
            });
            (
                weighed[i].bytes.saturating_sub(bytes),
                weighed[i].disk.saturating_sub(disk),
            )
        })
        .collect()
}

/// What follows the numbers: the disk they are on and how full it is, or each
/// disk's share when they are summed over several.
pub fn after(parts: &[Part], weighed: &[DirUsage], filtered: bool) -> String {
    let shares = own(parts, weighed);
    // A disk mounted inside with nothing of it indexed has no share to name.
    let parts: Vec<(&Part, Option<&(u64, u64)>)> = parts
        .iter()
        .enumerate()
        .filter(|(i, p)| p.holds || weighed.get(*i).is_none_or(|w| w.files > 0 || w.bytes > 0))
        .map(|(i, p)| (p, shares.get(i)))
        .collect();
    let Some((first, _)) = parts.first() else {
        return String::new();
    };
    let mut out = String::new();
    let width = parts.iter().map(|(p, _)| shown(p).len()).max().unwrap_or(0);
    if parts.len() == 1 {
        out.push_str(&format!(
            "\nOn the disk {}.\n",
            line(first, width).trim_end()
        ));
    } else {
        out.push_str(&format!(
            "\nThe numbers above are summed over {} disks:\n",
            parts.len()
        ));
        for (p, share) in &parts {
            let share = match share {
                Some((bytes, disk)) => format!(
                    " — {} of the size above, {} of 'on disk'",
                    format_size(*bytes, BINARY),
                    format_size(*disk, BINARY)
                ),
                None => " — in the sum, not weighed apart".to_owned(),
            };
            out.push_str(&format!("  {}{share}\n", line(p, width)));
        }
    }
    let parts = parts.iter().map(|(p, _)| *p);
    for p in
        parts.filter(|p| !filtered && p.disk.volume.size > 0 && shares_blocks(&p.disk.volume.fs))
    {
        let v = &p.disk.volume;
        out.push_str(&format!(
            "{} is {}: 'on disk' there is counted before compression, and blocks that \
             copies and snapshots share are counted once a file, so it can be more than \
             the disk holds. What that disk has really given up is its size less its \
             free space, about {} — for everything on it, indexed or not.\n",
            shown(p),
            v.fs,
            format_size(v.size.saturating_sub(v.free), BINARY)
        ));
    }
    out
}

/// Every disk and how full it is, for the tool that says what is indexed.
pub fn everywhere(disks: &[Disk]) -> String {
    let every: Vec<Part> = disks
        .iter()
        .flat_map(|d| d.volume.roots.iter().map(move |r| (d, plain(r))))
        .map(|(disk, root)| Part {
            disk,
            root,
            holds: false,
        })
        .collect();
    if every.is_empty() {
        return String::new();
    }
    let width = every.iter().map(|p| shown(p).len()).max().unwrap_or(0);
    let mut out = String::from("Disks:\n");
    for p in &every {
        let state = if p.disk.state.indexed() {
            ""
        } else {
            " — not indexed as a whole"
        };
        out.push_str(&format!("  {}{state}\n", line(p, width).trim_end()));
    }
    out
}

fn shares_blocks(fs: &str) -> bool {
    SHARED.iter().any(|s| fs.eq_ignore_ascii_case(s))
}

/// Where a part is, as a person writes it: the root of everything is `/`.
fn shown<'a>(p: &'a Part) -> &'a str {
    if p.root.is_empty() { "/" } else { &p.root }
}

/// `/mnt/depo  ntfs3  1.8 TiB, 300 GiB free (84% full)`.
fn line(p: &Part, width: usize) -> String {
    let v = &p.disk.volume;
    let space = if v.size == 0 {
        // A share is not asked: a dead one would hold every answer up.
        "size and free space not asked".to_owned()
    } else {
        format!(
            "{}, {} free ({}% full)",
            format_size(v.size, BINARY),
            format_size(v.free, BINARY),
            full(v.size, v.free)
        )
    };
    format!("{:<width$}  {}  {space}", shown(p), v.fs)
}

/// How full, rounded down: 99.6% full is not yet 100%.
fn full(size: u64, free: u64) -> u64 {
    (u128::from(size.saturating_sub(free)) * 100 / u128::from(size.max(1))) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_proto::{DiskState, Seen, Volume, VolumeKind};

    const GIB: u64 = 1 << 30;

    fn disk(root: &str, fs: &str, size: u64, free: u64) -> Disk {
        Disk {
            volume: Volume {
                id: format!("uuid:{root}"),
                roots: vec![root.into()],
                label: String::new(),
                kind: VolumeKind::Fixed,
                fs: fs.into(),
                size: size * GIB,
                free: free * GIB,
            },
            state: DiskState::Auto,
            seen: Seen::default(),
        }
    }

    fn weighs(bytes: u64, on_disk: u64) -> DirUsage {
        DirUsage {
            bytes: bytes * GIB,
            disk: on_disk * GIB,
            ..Default::default()
        }
    }

    /// The owner's machine: a btrfs system disk at 99%, and Depo inside it.
    fn machine() -> Vec<Disk> {
        vec![
            disk("/", "btrfs", 652, 13),
            disk("/mnt/depo", "ntfs3", 1863, 300),
        ]
    }

    fn roots<'a>(parts: &'a [Part]) -> Vec<(&'a str, bool)> {
        parts.iter().map(|p| (p.root.as_str(), p.holds)).collect()
    }

    #[test]
    fn a_folder_is_on_the_disk_with_the_longest_root_above_it() {
        let disks = machine();
        assert_eq!(roots(&parts("/home/u", &disks)), [("", true)]);
        assert_eq!(
            roots(&parts("/mnt/depo/x/", &disks)),
            [("/mnt/depo", true)],
            "not on `/`, which every path is under"
        );
        assert_eq!(
            roots(&parts("/mnt/depot", &disks)),
            [("", true)],
            "a root is whole components"
        );
    }

    #[test]
    fn a_folder_holding_a_mount_point_names_both_disks() {
        let disks = machine();
        let both = [("", true), ("/mnt/depo", false)];
        assert_eq!(roots(&parts("/", &disks)), both);
        assert_eq!(roots(&parts("", &disks)), both, "everything indexed");
        assert_eq!(roots(&parts("/mnt", &disks)), both);
    }

    #[test]
    fn a_drive_letter_is_a_root_like_any_other() {
        let disks = vec![disk("C:\\", "NTFS", 500, 100), disk("D:\\", "NTFS", 900, 1)];
        assert_eq!(roots(&parts("D:/Projeler", &disks)), [("D:", true)]);
        assert_eq!(
            roots(&parts("", &disks)),
            [("C:", false), ("D:", false)],
            "nothing holds them both"
        );
    }

    /// The defect: `/` weighed 1.65 TiB on a 652 GiB disk, Depo's files in it.
    #[test]
    fn each_disk_is_given_its_own_share_of_a_sum_across_them() {
        let disks = machine();
        let parts = parts("/", &disks);
        let weighed = [weighs(1690, 1700), weighs(1000, 1001)];
        assert_eq!(
            own(&parts, &weighed),
            [(690 * GIB, 699 * GIB), (1000 * GIB, 1001 * GIB)]
        );
        let said = after(&parts, &weighed, false);
        assert!(said.contains("summed over 2 disks"), "{said}");
        assert!(
            said.contains("690 GiB of the size above, 699 GiB of 'on disk'"),
            "{said}"
        );
        assert!(said.contains("13 GiB free (98% full)"), "{said}");
    }

    #[test]
    fn a_disk_mounted_inside_another_mounted_one_is_taken_off_once() {
        let disks = vec![
            disk("/", "ext4", 100, 50),
            disk("/a", "ext4", 100, 50),
            disk("/a/b", "ext4", 100, 50),
        ];
        let parts = parts("/", &disks);
        let weighed = [weighs(60, 60), weighs(30, 30), weighs(10, 10)];
        let bytes: Vec<u64> = own(&parts, &weighed).iter().map(|s| s.0 / GIB).collect();
        assert_eq!(bytes, [30, 20, 10]);
    }

    /// The other defect: 925 GiB "on disk" in a home on a 652 GiB disk.
    #[test]
    fn a_disk_that_shares_blocks_says_what_it_has_really_given_up() {
        let disks = machine();
        let parts = parts("/home/u", &disks);
        let said = after(&parts, &[weighs(700, 925)], false);
        assert!(said.contains("On the disk /  btrfs  652 GiB"), "{said}");
        assert!(said.contains("/ is btrfs"), "{said}");
        assert!(said.contains("about 639 GiB"), "{said}");
        let depo = super::parts("/mnt/depo", &disks);
        assert!(
            !after(&depo, &[weighs(1, 1)], false).contains("before compression"),
            "ntfs3 counts a file's own blocks"
        );
    }

    #[test]
    fn a_filtered_weight_is_not_set_against_the_disk() {
        let disks = machine();
        let parts = parts("/home/u", &disks);
        let said = after(&parts, &[weighs(7, 9)], true);
        assert!(said.contains("13 GiB free"), "{said}");
        assert!(!said.contains("really given up"), "{said}");
    }

    #[test]
    fn a_share_is_named_without_a_size_nobody_asked_for() {
        let disks = vec![disk("/", "ext4", 100, 50), disk("/srv/nfs", "nfs4", 0, 0)];
        let said = after(&parts("/srv/nfs/x", &disks), &[weighs(1, 1)], false);
        assert!(
            said.contains("nfs4  size and free space not asked"),
            "{said}"
        );
    }

    /// An AppImage's mount under a home is a disk to the mount table.
    #[test]
    fn a_disk_inside_with_nothing_indexed_on_it_is_not_a_share() {
        let disks = machine();
        let parts = parts("/", &disks);
        let said = after(&parts, &[weighs(5, 5), weighs(0, 0)], false);
        assert!(said.contains("On the disk /  btrfs"), "{said}");
        assert!(!said.contains("depo"), "{said}");
    }

    #[test]
    fn a_disk_beyond_the_ones_weighed_apart_stays_in_the_sum() {
        let disks = machine();
        let parts = parts("/", &disks);
        let said = after(&parts, &[weighs(5, 5)], false);
        assert!(said.contains("in the sum, not weighed apart"), "{said}");
    }

    #[test]
    fn every_disk_is_listed_with_how_full_it_is() {
        let mut disks = machine();
        disks[1].state = DiskState::Off;
        let said = everywhere(&disks);
        assert!(
            said.contains("/          btrfs  652 GiB, 13 GiB free"),
            "{said}"
        );
        assert!(
            said.contains("(83% full) — not indexed as a whole"),
            "{said}"
        );
        assert_eq!(everywhere(&[]), "");
    }

    #[test]
    fn nearly_full_is_not_yet_full() {
        assert_eq!(full(1000, 4), 99);
        assert_eq!(full(0, 0), 0);
    }
}
