//! The public API against mount tables written out by hand.

use scour_volumes::{
    Kind, MacDisk, MacMount, Probe, Volume, mac_volumes, parse_mountinfo, volumes,
};

/// A machine whose answers are fixed: USB devices are removable, every block
/// device has a UUID named after it, and every disk is a terabyte.
struct Fixed;

impl Probe for Fixed {
    fn names(&self, source: &str) -> (Option<String>, Option<String>) {
        let name = source.trim_start_matches("/dev/");
        let label = (name == "sdb1").then(|| "Yedek".to_string());
        (Some(format!("U-{name}")), label)
    }
    fn removable(&self, source: &str) -> bool {
        source == "/dev/sdb1"
    }
    fn size(&self, _at: &str) -> u64 {
        1 << 40
    }
    fn free(&self, _at: &str) -> u64 {
        1 << 30
    }
}

/// This machine's shape: btrfs subvolumes for `/` and `/home`, an NTFS disk,
/// an EFI partition, a USB stick, two shares, a container, a snap and a bind.
const TABLE: &str = "\
22 1 0:30 /@ / rw,noatime - btrfs /dev/nvme1n1p5 rw,ssd
23 22 0:30 /@home /home rw,noatime - btrfs /dev/nvme1n1p5 rw,ssd
24 22 0:5 / /proc rw - proc proc rw
25 22 0:22 / /run rw - tmpfs tmpfs rw
26 22 259:1 / /boot/efi rw - vfat /dev/nvme1n1p1 rw
27 22 259:7 / /mnt/depo rw - ntfs3 /dev/nvme0n1p2 rw
28 25 8:17 / /run/media/hasan/Yedek rw - exfat /dev/sdb1 rw
29 22 0:50 / /srv/nfs rw - nfs4 nas:/export rw
30 22 0:51 / /mnt/paylas rw - cifs //nas/paylas rw
31 22 0:60 / /var/lib/docker/overlay2/x/merged rw - overlay overlay rw
32 22 7:3 / /snap/core22/1 ro - squashfs /dev/loop3 ro
33 22 0:30 /@home/hasan/proje /srv/proje rw - btrfs /dev/nvme1n1p5 rw
";

fn found() -> Vec<Volume> {
    volumes(&parse_mountinfo(TABLE), &Fixed)
}

fn at<'a>(v: &'a [Volume], root: &str) -> Option<&'a Volume> {
    v.iter().find(|x| x.roots.iter().any(|r| r == root))
}

#[test]
fn every_disk_a_person_keeps_files_on_is_a_volume_and_nothing_else_is() {
    let v = found();
    let roots: Vec<Vec<String>> = v.iter().map(|x| x.roots.clone()).collect();
    assert_eq!(
        roots,
        [
            vec!["/"],
            vec!["/mnt/depo"],
            vec!["/run/media/hasan/Yedek"],
            vec!["/srv/nfs"],
            vec!["/mnt/paylas"],
        ],
        "proc, tmpfs, the EFI partition, a container, a snap and a bind mount are not disks, \
         and `/home` is the same disk as `/`, inside it"
    );
}

#[test]
fn each_volume_says_what_kind_it_is() {
    let v = found();
    let kind = |root| at(&v, root).map(|x| x.kind);
    assert_eq!(kind("/"), Some(Kind::System));
    assert_eq!(kind("/mnt/depo"), Some(Kind::Fixed));
    assert_eq!(kind("/run/media/hasan/Yedek"), Some(Kind::Removable));
    assert_eq!(kind("/srv/nfs"), Some(Kind::Network));
    assert_eq!(kind("/mnt/paylas"), Some(Kind::Network));
    assert!(Kind::Fixed.is_built_in() && Kind::System.is_built_in());
    assert!(!Kind::Removable.is_built_in() && !Kind::Network.is_built_in());
}

#[test]
fn an_id_is_the_filesystems_and_survives_a_remount() {
    let v = found();
    let id = |root| at(&v, root).map(|x| x.id.clone()).unwrap_or_default();
    assert_eq!(id("/"), "uuid:U-nvme1n1p5");
    assert_eq!(id("/mnt/depo"), "uuid:U-nvme0n1p2");
    assert_eq!(id("/srv/nfs"), "net:nas:/export");
}

/// A pool and a subvolume mounted side by side are one disk with two roots;
/// the system's disk is the system's however its places were listed.
#[test]
fn one_filesystem_in_two_separate_places_is_one_volume_with_both() {
    let table = "\
50 1 0:30 /@data /data rw - btrfs /dev/sda2 rw
51 1 0:30 / /pool rw - btrfs /dev/sda2 rw
52 1 0:31 /@ / rw - btrfs /dev/sda3 rw
53 1 0:31 /@home /home rw - btrfs /dev/sda3 rw
";
    let v = volumes(&parse_mountinfo(table), &Fixed);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(v[0].roots, ["/data", "/pool"]);
    assert_eq!(v[1].roots, ["/"]);
    assert_eq!(v[1].kind, Kind::System);
}

#[test]
fn a_share_is_not_asked_for_its_size_and_a_disk_is() {
    let v = found();
    assert_eq!(at(&v, "/srv/nfs").map(|x| x.size), Some(0));
    assert_eq!(at(&v, "/mnt/depo").map(|x| x.size), Some(1 << 40));
    assert_eq!(at(&v, "/srv/nfs").map(|x| x.free), Some(0));
    assert_eq!(at(&v, "/mnt/depo").map(|x| x.free), Some(1 << 30));
    assert_eq!(
        at(&v, "/run/media/hasan/Yedek").map(|x| x.label.as_str()),
        Some("Yedek")
    );
}

#[test]
fn a_disc_is_a_disc_wherever_it_is_mounted_and_a_disk_under_media_is_plugged_in() {
    let table = "\
40 1 8:1 / / rw - ext4 /dev/sda1 rw
41 40 11:0 / /media/cdrom ro - iso9660 /dev/sr0 ro
42 40 8:33 / /data rw - ext4 /dev/sdc1 rw
43 40 11:1 / /run/media/u/FILM ro - udf /dev/sr1 ro
44 40 8:49 / /media/usb rw - vfat /dev/sdd1 rw
";
    let v = volumes(&parse_mountinfo(table), &Fixed);
    let kind = |root| at(&v, root).map(|x| x.kind);
    assert_eq!(kind("/media/cdrom"), Some(Kind::Optical));
    assert_eq!(kind("/run/media/u/FILM"), Some(Kind::Optical));
    assert_eq!(kind("/media/usb"), Some(Kind::Removable));
    assert_eq!(kind("/data"), Some(Kind::Fixed));
    assert!(!Kind::Optical.is_built_in());
    assert_eq!(Kind::Optical.as_str(), "optical");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn this_machine_has_a_system_volume() {
    let v = scour_volumes::look();
    assert!(
        v.iter()
            .any(|x| x.roots.iter().any(|r| r == "/") && x.kind == Kind::System),
        "no `/` among {v:?}"
    );
    let system = v.iter().find(|x| x.kind == Kind::System).expect("checked");
    assert!(
        system.free > 0 && system.free <= system.size,
        "free space is a part of the size: {system:?}"
    );
    assert!(scour_volumes::free("/") <= system.size);
    assert_eq!(scour_volumes::free("/no/such/place/at/all"), 0);
}

/// A Mac's own mounts, a USB disk, an installer's image, an image kept as a
/// disk, a share and a card, as `getfsstat` and Disk Arbitration tell them.
#[test]
fn a_macs_volumes_are_what_finder_shows_and_no_installer() {
    let mount = |from: &str, at: &str, fs: &str| MacMount {
        from: from.into(),
        at: at.into(),
        fs: fs.into(),
        browse: true,
        local: true,
        size: 1000,
        free: 10,
        ..MacMount::default()
    };
    let hidden = |m: MacMount| MacMount { browse: false, ..m };
    let read_only = |m: MacMount| MacMount {
        read_only: true,
        ..m
    };
    let mounts = [
        read_only(mount("/dev/disk3s1s1", "/", "apfs")),
        hidden(mount("devfs", "/dev", "devfs")),
        hidden(mount("/dev/disk3s6", "/System/Volumes/VM", "apfs")),
        hidden(mount("/dev/disk3s5", "/System/Volumes/Data", "apfs")),
        hidden(mount("phone", "/Users/u/Library/DeviceFS", "devicefs")),
        mount("/dev/disk4s1", "/Volumes/Yedek", "exfat"),
        read_only(mount("/dev/disk8s1", "/Volumes/Kur", "hfs")),
        mount("/dev/disk9s1", "/Volumes/Kasa", "apfs"),
        MacMount {
            local: false,
            ..mount("//u@nas/ortak", "/Volumes/ortak", "smbfs")
        },
        mount("/dev/disk5s1", "/Volumes/KART", "msdos"),
        mount("/dev/disk3s9", "/Volumes/Veri", "apfs"),
        read_only(mount("/dev/disk6", "/Volumes/FILM", "udf")),
        mount("/dev/disk7s1", "/Volumes/Adsiz", "msdos"),
    ];
    let disk = |from: &str| {
        let d = |uuid: &str, label: &str| MacDisk {
            uuid: Some(uuid.into()),
            label: Some(label.into()),
            ..MacDisk::default()
        };
        let built_in = |d: MacDisk| MacDisk {
            built_in: true,
            ..d
        };
        let image = |d: MacDisk| MacDisk { image: true, ..d };
        match from {
            "/dev/disk3s1s1" => built_in(d("SEAL", "Macintosh HD")),
            "/dev/disk3s5" => built_in(d("DATA", "Data")),
            "/dev/disk3s9" => built_in(d("VERI", "Veri")),
            "/dev/disk4s1" => d("USB", "Yedek"),
            "/dev/disk5s1" => d("CARD", "KART"),
            "/dev/disk6" => MacDisk {
                disc: true,
                ..d("DISC", "FILM")
            },
            "/dev/disk8s1" => image(d("INST", "Kur")),
            "/dev/disk9s1" => image(d("KASA", "Kasa")),
            _ => MacDisk::default(),
        }
    };
    let found = mac_volumes(&mounts, &disk);
    let said: Vec<(&str, &str, Kind)> = found
        .iter()
        .map(|v| (v.id.as_str(), v.name(), v.kind))
        .collect();
    assert_eq!(
        said,
        [
            ("uuid:DATA", "Macintosh HD", Kind::System),
            ("uuid:USB", "Yedek", Kind::Removable),
            ("uuid:KASA", "Kasa", Kind::Removable),
            ("net://u@nas/ortak", "/Volumes/ortak", Kind::Network),
            ("uuid:CARD", "KART", Kind::Removable),
            ("uuid:VERI", "Veri", Kind::Fixed),
            ("uuid:DISC", "FILM", Kind::Optical),
            ("dev:/dev/disk7s1", "/Volumes/Adsiz", Kind::Removable),
        ]
    );
    assert_eq!((found[0].size, found[0].free), (1000, 10));
    assert_eq!(
        (found[3].size, found[3].free),
        (0, 0),
        "a share is not asked"
    );
}

/// Nothing mounted while it waits: it comes back at the timeout, saying no.
/// A mount at that moment would make this a yes, which is why the bound is
/// the only thing asserted when it is one.
#[test]
fn waiting_with_nothing_mounted_ends_at_the_timeout() {
    let mut changes = scour_volumes::Changes::new();
    let began = std::time::Instant::now();
    let changed = changes.wait(std::time::Duration::from_millis(150));
    let took = began.elapsed();
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    if !changed {
        assert!(took >= std::time::Duration::from_millis(140), "{took:?}");
    }
}
