//! Whose a file is: what somebody would look for, against what the system, its
//! programs and their tools keep for themselves.
//!
//! By the path alone, so a file has one answer on every machine that sees its
//! disk: a Windows disk is read the same from Linux, a phone's card from a Mac.
//! A name that could be somebody's is somebody's: a wrong name here hides a file.

mod names;
#[cfg(test)]
mod tests;

use names::*;

/// What a path's folders have said so far. One byte, so an index keeps one a
/// folder and asks a row's name alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    /// Before the first name of a path.
    Start,
    /// `/` of a system that runs.
    Root,
    /// `C:`, where Windows itself is.
    SystemDrive,
    /// The top of any other disk.
    Disk,
    /// What holds disks, one each: `/mnt`, `/Volumes`.
    Disks,
    /// `/run`, `/media` and `/media/<user>`.
    Run,
    Media,
    MediaUser,
    /// `/storage` and `/storage/emulated` of a phone.
    Storage,
    Emulated,
    /// `/System` and `/System/Volumes` of a Mac, `/var` of Linux.
    System,
    SystemVolumes,
    Var,
    /// `/Users`, on a Mac or Windows, and a home in it.
    Users,
    UserHome,
    /// `/home`, and a home in it.
    Homes,
    Home,
    /// A Mac's `~/Library`, which holds iCloud Drive and other clouds' folders.
    Library,
    Clouds,
    CloudApp,
    Cloud,
    /// An ordinary folder or file.
    Plain,
    /// A folder shown as one thing: an application, a photo library.
    Package,
    /// Folders whose name says nothing until the next one does.
    Target,
    Build,
    Output,
    Vendor,
    Go,
    Android,
    Windows,
    VarLike,
    Nix,
    Workdir,
    /// Not somebody's, nor anything in it.
    Away,
}

/// Whether the file or folder at `path` is somebody's own.
pub fn is_own(path: &str) -> bool {
    Place::of(path).is_own()
}

impl Place {
    /// What the whole of `path`, written with `/`, comes to.
    pub fn of(path: &str) -> Place {
        path.split('/')
            .filter(|name| !name.is_empty())
            .fold(Place::Start, |at, name| at.enter(name.as_bytes()))
    }

    /// Whether what is here is somebody's, rather than the way to it.
    pub fn is_own(self) -> bool {
        use Place::*;
        matches!(
            self,
            Disk | UserHome
                | Home
                | Plain
                | Package
                | Target
                | Build
                | Output
                | Vendor
                | Go
                | Android
                | Windows
                | VarLike
                | Nix
                | Workdir
        )
    }

    /// Whether a search inside this folder is one of the system's files: asked
    /// for by name, they are shown.
    pub fn is_the_systems(self) -> bool {
        use Place::*;
        matches!(
            self,
            Away | Package | Library | Clouds | CloudApp | System | Run | Var
        )
    }

    /// The place `name` is in this one. Case is set aside for ASCII, as the
    /// disks of Windows and of a Mac do; so a folded name is read the same.
    pub fn enter(self, name: &[u8]) -> Place {
        use Place::*;
        if self == Away || self == Package || name.first() == Some(&b'.') {
            return Away;
        }
        let mut buffer = [0u8; LONGEST];
        let low = lower(name, &mut buffer);
        match self {
            Start if name.len() == 2 && name[1] == b':' => match low {
                b"c:" => SystemDrive,
                _ => Disk,
            },
            Start | Root => in_root(name, low),
            SystemDrive => match low {
                b"windows" | b"recovery" | b"inetpub" | b"intel" | b"amd" | b"nvidia" => Away,
                _ => in_disk(name, low),
            },
            Disk => in_disk(name, low),
            Disks | MediaUser | Emulated => Disk,
            Run => match low {
                b"media" => Media,
                _ => Away,
            },
            Media => MediaUser,
            Storage => match low {
                b"emulated" => Emulated,
                b"self" => Away,
                _ => Disk,
            },
            System => match low {
                b"volumes" => SystemVolumes,
                _ => Away,
            },
            SystemVolumes => match low {
                b"data" => Root,
                _ => Away,
            },
            Var => match low {
                b"home" => Homes,
                b"mnt" => Disks,
                _ => Away,
            },
            Users => match low {
                b"default" | b"default user" | b"all users" | b"defaultapppool" => Away,
                b"desktop.ini" => Away,
                _ => UserHome,
            },
            Homes => match low {
                b"linuxbrew" | b"lost+found" => Away,
                _ => Home,
            },
            UserHome => in_user_home(name, low),
            Home => in_home(name, low),
            Library => match low {
                b"mobile documents" => Clouds,
                b"cloudstorage" => Disks,
                _ => Away,
            },
            Clouds => match low {
                b"com~apple~clouddocs" => Cloud,
                _ => CloudApp,
            },
            CloudApp => match low {
                b"documents" => Cloud,
                _ => Away,
            },
            Target if is_in_target(low) => Away,
            Build if is_in_build(low) => Away,
            Output if matches!(low, b"debug" | b"release" | b"x64" | b"x86") => Away,
            Vendor if is_in_vendor(low) => Away,
            Go if matches!(low, b"pkg" | b"bin") => Away,
            Android if matches!(low, b"data" | b"obb" | b"sdk" | b"avd") => Away,
            Windows if is_in_windows(low) => Away,
            VarLike if is_in_var(low) => Away,
            Nix if matches!(low, b"store" | b"var") => Away,
            Workdir if is_in_workdir(low) => Away,
            _ => in_folder(name, low),
        }
    }
}
