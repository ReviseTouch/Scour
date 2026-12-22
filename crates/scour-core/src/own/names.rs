//! The names the rule knows: what systems and tools call their own folders.

use super::Place;

/// The longest name any table here holds, and one more.
pub(super) const LONGEST: usize = 32;

/// `name` in small letters; empty for a name longer than any looked for.
pub(super) fn lower<'a>(name: &[u8], buffer: &'a mut [u8; LONGEST]) -> &'a [u8] {
    let Some(into) = buffer.get_mut(..name.len()) else {
        return &[];
    };
    into.copy_from_slice(name);
    into.make_ascii_lowercase();
    into
}

pub(super) fn in_root(name: &[u8], low: &[u8]) -> Place {
    use Place::*;
    match low {
        b"users" => Users,
        b"home" => Homes,
        b"run" => Run,
        b"media" => Media,
        b"mnt" | b"volumes" => Disks,
        b"storage" => Storage,
        b"sdcard" => Disk,
        b"system" => System,
        b"var" => Var,
        b"bin" | b"boot" | b"cores" | b"dev" | b"efi" | b"lib" | b"lib32" | b"lib64"
        | b"library" | b"libx32" | b"network" | b"nix" | b"opt" | b"ostree" | b"private"
        | b"proc" | b"root" | b"sbin" | b"snap" | b"swapfile" | b"sys" | b"sysroot" | b"tmp" => {
            Away
        }
        _ if low.starts_with(b"vmlinuz") || low.starts_with(b"initrd.img") => Away,
        _ => in_disk(name, low),
    }
}

/// The top of a disk, which may be another system's: only names nobody gives a
/// folder of their own. `dev` and `lib` are not among them.
pub(super) fn in_disk(name: &[u8], low: &[u8]) -> Place {
    use Place::*;
    match low {
        b"users" => Users,
        b"home" | b"@home" => Homes,
        // A Btrfs disk's own top, its system in one folder.
        b"@" => Root,
        b"@cache" | b"@log" | b"@root" | b"@snapshots" | b"@tmp" | b"@var" => Away,
        b"windows.old" => Disk,
        b"boot" | b"etc" | b"lib64" | b"proc" | b"sbin" | b"timeshift" | b"usr" => Away,
        b"config.msi" | b"documents and settings" | b"msocache" | b"perflogs" => Away,
        b"bootmgr" | b"bootnxt" | b"bootsect.bak" | b"dumpstack.log" | b"dumpstack.log.tmp"
        | b"hiberfil.sys" | b"pagefile.sys" | b"swapfile.sys" => Away,
        _ if name.first() == Some(&b'$') => Away,
        _ => in_folder(name, low),
    }
}

/// A home on a Mac or Windows. The old names Windows keeps as links are its own.
pub(super) fn in_user_home(name: &[u8], low: &[u8]) -> Place {
    use Place::*;
    match low {
        b"library" => Library,
        b"application data" | b"local settings" | b"nethood" | b"printhood" | b"sendto"
        | b"start menu" => Away,
        _ if low.starts_with(b"ntuser.") => Away,
        _ => in_home(name, low),
    }
}

pub(super) fn in_home(name: &[u8], low: &[u8]) -> Place {
    match low {
        b"snap" => Place::Away,
        _ => in_folder(name, low),
    }
}

/// Any folder: what tools and systems leave in the middle of somebody's own.
pub(super) fn in_folder(name: &[u8], low: &[u8]) -> Place {
    use Place::*;
    match low {
        b"node_modules" | b"bower_components" | b"__pycache__" | b"site-packages"
        | b"dist-packages" | b"venv" | b"virtualenv" | b"miniconda3" | b"anaconda3"
        | b"miniforge3" | b"mambaforge" | b"cmakefiles" | b"deriveddata" | b"xcuserdata"
        | b"__macosx" | b"@eadir" | b"steamapps" => Away,
        b"appdata"
        | b"program files"
        | b"program files (x86)"
        | b"programdata"
        | b"$recycle.bin"
        | b"system volume information"
        | b"lost+found"
        | b"lost.dir" => Away,
        b"desktop.ini" | b"thumbs.db" | b"ehthumbs.db" | b"icon\r" => Away,
        b"target" => Target,
        b"build" => Build,
        b"bin" | b"obj" => Output,
        b"vendor" => Vendor,
        b"go" => Go,
        b"android" => Android,
        b"windows" => Windows,
        b"var" => VarLike,
        b"nix" => Nix,
        _ if low.starts_with(b"workdir") => Workdir,
        // The lock Office keeps beside an open document.
        _ if name.starts_with(b"~$") => Away,
        _ => match name.iter().rposition(|&b| b == b'.') {
            Some(dot) => by_ending(&name[dot + 1..]),
            None => Plain,
        },
    }
}

/// A folder that is one thing to whoever opens it, or what a compiler leaves.
pub(super) fn by_ending(ending: &[u8]) -> Place {
    let mut buffer = [0u8; LONGEST];
    match lower(ending, &mut buffer) {
        b"app" | b"appex" | b"aplibrary" | b"bundle" | b"docset" | b"dsym" | b"fcpbundle"
        | b"framework" | b"imovielibrary" | b"kext" | b"key" | b"lrdata" | b"mlpackage"
        | b"musiclibrary" | b"numbers" | b"pages" | b"photolibrary" | b"photoslibrary"
        | b"playground" | b"plugin" | b"prefpane" | b"qlgenerator" | b"rtfd" | b"saver"
        | b"sparsebundle" | b"tvlibrary" | b"xcarchive" | b"xcframework" | b"xcodeproj"
        | b"xcresult" | b"xcworkspace" => Place::Package,
        b"class" | b"dex" | b"dill" | b"dwo" | b"gcda" | b"gch" | b"gcno" | b"ilk" | b"o"
        | b"pch" | b"pyc" | b"pyo" | b"rlib" | b"rmeta" => Place::Away,
        _ => Place::Plain,
    }
}

/// Cargo's and Maven's. Cargo's own folder of a platform is named after it.
pub(super) fn is_in_target(low: &[u8]) -> bool {
    matches!(
        low,
        b"classes"
            | b"criterion"
            | b"debug"
            | b"doc"
            | b"flycheck0"
            | b"generated-sources"
            | b"maven-status"
            | b"package"
            | b"release"
            | b"rust-analyzer"
            | b"surefire-reports"
            | b"test-classes"
            | b"tmp"
    ) || [
        b"aarch64-".as_slice(),
        b"armv7-",
        b"i686-",
        b"riscv",
        b"thumbv",
        b"wasm32-",
        b"x86_64-",
    ]
    .iter()
    .any(|arch| low.starts_with(arch))
}

/// Gradle's, CMake's, Python's and Flutter's.
pub(super) fn is_in_build(low: &[u8]) -> bool {
    matches!(
        low,
        b"app"
            | b"classes"
            | b"flutter_assets"
            | b"generated"
            | b"intermediates"
            | b"ios"
            | b"kotlin"
            | b"libs"
            | b"linux"
            | b"macos"
            | b"outputs"
            | b"reports"
            | b"tmp"
            | b"windows"
    ) || low.starts_with(b"temp.")
        || low.starts_with(b"lib.")
        || low.starts_with(b"bdist.")
}

/// LibreOffice's: a folder for each kind of thing it makes.
pub(super) fn is_in_workdir(low: &[u8]) -> bool {
    low == b"dep"
        || low.ends_with(b"object")
        || low.ends_with(b"tarball")
        || low.ends_with(b"target")
}

/// Go's modules, Ruby's and PHP's.
pub(super) fn is_in_vendor(low: &[u8]) -> bool {
    matches!(
        low,
        b"bundle"
            | b"composer"
            | b"github.com"
            | b"go.uber.org"
            | b"golang.org"
            | b"google.golang.org"
            | b"gopkg.in"
            | b"k8s.io"
    )
}

/// A Windows on another disk, by the folders only it has.
pub(super) fn is_in_windows(low: &[u8]) -> bool {
    matches!(
        low,
        b"apppatch"
            | b"assembly"
            | b"boot"
            | b"cursors"
            | b"diagnostics"
            | b"fonts"
            | b"globalization"
            | b"help"
            | b"ime"
            | b"immersivecontrolpanel"
            | b"inf"
            | b"installer"
            | b"logs"
            | b"microsoft.net"
            | b"panther"
            | b"policydefinitions"
            | b"prefetch"
            | b"resources"
            | b"servicing"
            | b"serviceprofiles"
            | b"shellcomponents"
            | b"shellexperiences"
            | b"softwaredistribution"
            | b"system"
            | b"system32"
            | b"systemapps"
            | b"systemresources"
            | b"syswow64"
            | b"temp"
            | b"winsxs"
    )
}

pub(super) fn is_in_var(low: &[u8]) -> bool {
    matches!(
        low,
        b"cache" | b"db" | b"lib" | b"log" | b"run" | b"spool" | b"tmp"
    )
}
