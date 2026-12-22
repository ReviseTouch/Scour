//! Which of a Mac's mounts are volumes a person would call a disk.
//!
//! A Mac mounts a dozen filesystems for itself: the sealed system, the data
//! laid over it, the recovery, a phone's files. It marks those as not to be
//! browsed, which is what Finder goes by, and so does this.

use crate::volume::{Kind, Volume};

/// One mounted filesystem, as `getfsstat` tells it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacMount {
    /// `/dev/disk3s5`, `//user@nas/share`.
    pub from: String,
    pub at: String,
    pub fs: String,
    /// Shown to people: not marked `nobrowse`.
    pub browse: bool,
    pub read_only: bool,
    /// Not over a network.
    pub local: bool,
    pub size: u64,
    pub free: u64,
}

/// What Disk Arbitration says of a mounted device; nothing of one it does not
/// know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacDisk {
    pub uuid: Option<String>,
    pub label: Option<String>,
    /// Inside the machine, and not a card that comes out of it.
    pub built_in: bool,
    /// A disk image: a file, opened as a disk.
    pub image: bool,
    /// A CD, DVD or Blu-ray.
    pub disc: bool,
}

/// Where the parts of the system volume are mounted. Everything a person has
/// in them is reached from `/`.
const PARTS: &str = "/System/Volumes/";
const DATA: &str = "/System/Volumes/Data";

/// The volumes among these mounts, in their order. The system and its data are
/// one, known by the data's UUID: the sealed half is another after an update.
/// A read-only image is left out — a program being installed, not a disk.
pub fn mac_volumes(mounts: &[MacMount], disk: &dyn Fn(&str) -> MacDisk) -> Vec<Volume> {
    let mut out: Vec<Volume> = Vec::new();
    for m in mounts {
        let system = m.at == "/";
        if !system && (!m.browse || m.at.starts_with(PARTS)) {
            continue;
        }
        let network = !m.local;
        let mut d = if network {
            MacDisk::default()
        } else {
            disk(&m.from)
        };
        if d.image && m.read_only && !system {
            continue;
        }
        if system && let Some(data) = mounts.iter().find(|m| m.at == DATA) {
            d.uuid = disk(&data.from).uuid.or(d.uuid);
        }
        let id = match (network, &d.uuid) {
            (true, _) => format!("net:{}", m.from),
            (false, Some(uuid)) => format!("uuid:{uuid}"),
            (false, None) => format!("dev:{}", m.from),
        };
        if out.iter().any(|v| v.id == id) {
            continue;
        }
        let kind = if system {
            Kind::System
        } else if network {
            Kind::Network
        } else if d.disc || matches!(m.fs.as_str(), "cd9660" | "cddafs" | "udf") {
            Kind::Optical
        } else if d.built_in && !d.image {
            Kind::Fixed
        } else {
            Kind::Removable
        };
        out.push(Volume {
            id,
            roots: vec![m.at.clone()],
            label: d.label.unwrap_or_default(),
            kind,
            fs: m.fs.clone(),
            size: if network { 0 } else { m.size },
            free: if network { 0 } else { m.free },
        });
    }
    out
}
