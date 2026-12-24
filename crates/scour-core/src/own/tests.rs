use super::*;

fn all(own: bool, paths: &[&str]) {
    for p in paths {
        assert_eq!(is_own(p), own, "{p}: {:?}", Place::of(p));
    }
}

#[test]
fn a_home_is_somebody_s_and_what_programs_keep_in_it_is_not() {
    all(
        true,
        &[
            "/Users/h",
            "/Users/h/Desktop/fatura.pdf",
            "/System/Volumes/Data/Users/h/Desktop/fatura.pdf",
            "/home/u/İndirilenler/rapor (1).pdf",
            "/home/u/Library/kitap.epub",
            "/var/home/u/notlar.txt",
            "C:/Users/h/Documents/dilekçe.docx",
            "/storage/emulated/0/DCIM/Camera/IMG_1.jpg",
            "/storage/1A2B-3C4D/DCIM/Camera/IMG_2.jpg",
        ],
    );
    all(
        false,
        &[
            "/",
            "/Users",
            "/home",
            "/Users/h/Library/Caches/x.db",
            "/Users/h/.zshrc",
            "/home/u/.config/fish/config.fish",
            "/home/u/snap/firefox/common/x",
            "C:/Users/h/AppData/Local/x/y.dat",
            "C:/Users/h/NTUSER.DAT",
            "C:/Users/Default/Desktop/x",
            "/storage/emulated/0/Android/data/com.x/files/a.jpg",
            "/storage/emulated/0/DCIM/.thumbnails/1.jpg",
        ],
    );
}

#[test]
fn a_cloud_s_folder_is_somebody_s_wherever_a_mac_keeps_it() {
    all(
        true,
        &[
            "/Users/h/Library/Mobile Documents/com~apple~CloudDocs/Vergi/2026.pdf",
            "/Users/h/Library/Mobile Documents/iCloud~md~obsidian/Documents/not.md",
            "/Users/h/Library/CloudStorage/GoogleDrive-x/My Drive/a.gdoc",
            "/storage/emulated/0/Android/media/com.whatsapp/WhatsApp/Media/a.jpg",
        ],
    );
    all(
        false,
        &[
            "/Users/h/Library/Mobile Documents",
            "/Users/h/Library/Mobile Documents/iCloud~md~obsidian/Settings/x",
        ],
    );
}

#[test]
fn the_system_is_not_and_a_folder_beside_it_is() {
    all(
        false,
        &[
            "/etc/hosts",
            "/usr/share/doc/a.txt",
            "/private/var/log/x.log",
            "/Library/Fonts/a.ttf",
            "/System/Library/x",
            "/opt/homebrew/bin/x",
            "/run/user/1000/x",
            "C:/Windows/notepad.exe",
            "C:/Program Files/x/readme.txt",
            "D:/Program Files (x86)/x/readme.txt",
            "C:/pagefile.sys",
            "D:/$RECYCLE.BIN/S-1/x.pdf",
        ],
    );
    all(
        true,
        &[
            "/veri/arsiv/2020.zip",
            "/srv/film/a.mkv",
            "/Applications/Firefox.app",
            "D:/dev/site/index.html",
            "D:/Windows/kurulum notlarım.txt",
        ],
    );
}

#[test]
fn another_disk_is_read_as_the_system_that_wrote_it() {
    all(
        true,
        &[
            "/run/media/u/YEDEK",
            "/run/media/u/YEDEK/lib/kitap.pdf",
            "/media/u/USB/tez.docx",
            "/mnt/win/Users/h/Desktop/a.docx",
            "/Volumes/KART/DCIM/100/IMG.JPG",
            "/mnt/top/@home/u/a.txt",
            "/mnt/win/Windows.old/Users/h/Desktop/a.docx",
        ],
    );
    all(
        false,
        &[
            "/run/media/u",
            "/mnt/win/Windows/System32/a.dll",
            "/mnt/win/Users/h/AppData/x",
            "/mnt/kok/usr/lib/a.so",
            "/mnt/kok/var/lib/docker/x",
            "/mnt/top/@/etc/fstab",
            "/mnt/win/System Volume Information/x",
        ],
    );
}

#[test]
fn what_tools_make_is_not_and_a_folder_of_the_same_name_is() {
    all(
        false,
        &[
            "/home/u/p/node_modules/x/index.js",
            "/home/u/p/target/debug/build/x",
            "/home/u/p/target/x86_64-pc-windows-msvc/release/a.exe",
            "/home/u/p/build/intermediates/x",
            "/home/u/p/src/a.o",
            "/home/u/p/.git/config",
            "/home/u/~$tez.docx",
            "/home/u/office/workdir/CxxObject/sal/a.txt",
            "/home/u/office/workdir.old/UnpackedTarball/icu/readme.txt",
            "/home/u/office/workdir/Dep/x.d",
            "/Users/h/Desktop/Icon\r",
            "/Applications/Firefox.app/Contents/Info.plist",
            "/Users/h/Pictures/Photos Library.photoslibrary/originals/0/x.jpg",
        ],
    );
    all(
        true,
        &[
            "/home/u/target/2026 hedefleri.xlsx",
            "/home/u/Build/plan.pdf",
            "/home/u/vendor/fatura.pdf",
            "/home/u/go/kurallar.pdf",
            "/home/u/workdir/tez.docx",
            "/home/u/workdir/Resimler/a.jpg",
            "/Users/h/Pictures/Photos Library.photoslibrary",
            "/Users/h/Desktop/Sunum.key",
        ],
    );
}

/// The index asks a folder once and then a row's folded name alone.
#[test]
fn a_name_is_read_the_same_folded() {
    use crate::text::{Folder, Unaccented};
    for name in ["Thumbs.db", "LIBRARY", "AppData", "Rapor İki.PDF", "X.App"] {
        let fold = Unaccented.fold(name);
        for at in [Place::Root, Place::UserHome, Place::Disk, Place::Plain] {
            assert_eq!(
                at.enter(name.as_bytes()).is_own(),
                at.enter(fold.as_bytes()).is_own(),
                "{name} in {at:?}"
            );
        }
    }
}

#[test]
fn a_folder_of_the_system_s_asked_for_is_told_from_the_way_to_one_s_own() {
    for p in ["/etc", "/Users/h/Library", "/usr/share", "/Users/h/.config"] {
        assert!(Place::of(p).is_the_systems(), "{p}");
    }
    for p in ["/", "/home", "/Users/h/Desktop", "/run/media/u/X", "/mnt"] {
        assert!(!Place::of(p).is_the_systems(), "{p}");
    }
}
