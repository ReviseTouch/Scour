//! A disk image — a virtual machine's, or a raw one — as sheets: what kind
//! of image it is, how large its disk is and how much of that the file
//! holds, what it is layered on, and the partitions on the disk, each with
//! its file system and the name it was given. Read where it lies, through
//! each format's own map, a few sectors at a time, whatever the image
//! weighs; nothing in it is unpacked to disk.

use std::fs::File;
use std::io::Read;

use scour_flow::{Block, Flow, GridRow, Sheet};

use crate::listing::{bytes, cell, grouped, read_at, sheet, unix_time, width_of};

/// Rows a sheet lists past its heading.
const ROWS: usize = scour_flow::MOST_SHEET_ROWS - 1;
/// Partitions listed at most: a GPT's 128, an MBR's chain of logical ones.
const MOST_PARTITIONS: usize = 128;
/// Bytes of a table, a descriptor or a compressed grain read at most.
const MOST_READ: u64 = 4 << 20;
/// Seconds from 1970 to 2000, where a VHD counts from.
const Y2K: u64 = 946_684_800;

pub(crate) fn get<const N: usize>(b: &[u8], at: usize) -> [u8; N] {
    b.get(at..at + N)
        .and_then(|s| s.try_into().ok())
        .unwrap_or([0; N])
}
pub(crate) fn le16(b: &[u8], at: usize) -> u64 {
    u64::from(u16::from_le_bytes(get(b, at)))
}
pub(crate) fn le32(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes(get(b, at)))
}
pub(crate) fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(get(b, at))
}
pub(crate) fn be16(b: &[u8], at: usize) -> u64 {
    u64::from(u16::from_be_bytes(get(b, at)))
}
pub(crate) fn be32(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_be_bytes(get(b, at)))
}
pub(crate) fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(get(b, at))
}

/// Text in a fixed field: up to its first NUL, spaces trimmed.
pub(crate) fn field(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_owned()
}

/// UTF-16 text in a fixed field, up to its first NUL.
pub(crate) fn utf16(b: &[u8], big: bool) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| {
            if big {
                u16::from_be_bytes(c)
            } else {
                u16::from_le_bytes(c)
            }
        })
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units).trim().to_owned()
}

/// A GUID as Windows writes it, its first three parts little-endian.
fn guid(b: &[u8]) -> String {
    let b: [u8; 16] = get(b, 0);
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        b[8],
        b[9],
        b[10..]
            .iter()
            .map(|x| format!("{x:02X}"))
            .collect::<String>()
    )
}

/// How the disk's bytes are found in the file.
enum Map {
    /// From an offset on, as they are.
    Raw(u64),
    /// QEMU's two levels of tables; `entry` is an L2 entry's width.
    Qcow {
        bits: u32,
        l1: u64,
        l1_size: u64,
        entry: u64,
        zstd: bool,
    },
    /// VMware's grain directory and tables, the grains deflated when `packed`.
    Vmdk {
        grain: u64,
        gd: u64,
        per_gt: u64,
        packed: bool,
    },
    /// VirtualBox's block map.
    Vdi {
        map: u64,
        data: u64,
        block: u64,
        extra: u64,
        blocks: u64,
    },
    /// A dynamic VHD's block table; each block after its sector bitmap.
    Vhd {
        bat: u64,
        block: u64,
        bitmap: u64,
        entries: u64,
    },
    /// A VHDX's block table, a sector bitmap's entry after every `chunk`.
    Vhdx { bat: u64, block: u64, chunk: u64 },
    /// Not read, and why.
    Closed(&'static str),
}

/// Where one block of the disk is.
enum Spot {
    Zero,
    At(u64),
    Packed { at: u64, len: u64, zlib: bool },
}

struct Image<'a> {
    file: &'a File,
    len: u64,
    map: Map,
    size: u64,
}

impl Image<'_> {
    fn file_at(&self, at: u64, n: usize) -> Option<Vec<u8>> {
        let mut b = vec![0u8; n];
        read_at(self.file, at, &mut b).then_some(b)
    }

    /// The block holding `pos`: how large the format's blocks are, and where
    /// this one lies.
    fn spot(&self, pos: u64) -> Option<(u64, Spot)> {
        Some(match self.map {
            Map::Raw(base) => {
                const B: u64 = 1 << 20;
                (B, Spot::At(base + pos / B * B))
            }
            Map::Qcow {
                bits,
                l1,
                l1_size,
                entry,
                zstd,
            } => {
                let cluster = 1u64 << bits;
                let per = cluster / entry;
                let n = pos >> bits;
                let (i, j) = (n / per, n % per);
                if i >= l1_size {
                    return Some((cluster, Spot::Zero));
                }
                let table = be64(&self.file_at(l1 + i * 8, 8)?, 0) & 0x00ff_ffff_ffff_fe00;
                if table == 0 {
                    return Some((cluster, Spot::Zero));
                }
                let e = be64(&self.file_at(table + j * entry, 8)?, 0);
                if e & (1 << 62) != 0 {
                    if zstd {
                        return None;
                    }
                    let x = 62 - (bits - 8);
                    let at = e & ((1 << x) - 1);
                    let more = (e >> x) & ((1 << (62 - x)) - 1);
                    let len = (more + 1) * 512 - (at & 511);
                    (
                        cluster,
                        Spot::Packed {
                            at,
                            len,
                            zlib: false,
                        },
                    )
                } else {
                    let at = e & 0x00ff_ffff_ffff_fe00;
                    (
                        cluster,
                        if at == 0 || e & 1 != 0 {
                            Spot::Zero
                        } else {
                            Spot::At(at)
                        },
                    )
                }
            }
            Map::Vmdk {
                grain,
                gd,
                per_gt,
                packed,
            } => {
                let n = pos / grain;
                let gt = le32(&self.file_at(gd + n / per_gt * 4, 4)?, 0);
                if gt == 0 {
                    return Some((grain, Spot::Zero));
                }
                let g = le32(&self.file_at(gt * 512 + n % per_gt * 4, 4)?, 0);
                if g <= 1 {
                    return Some((grain, Spot::Zero));
                }
                if packed {
                    // A grain marker: the sector it is for, then its length.
                    let m = self.file_at(g * 512, 12)?;
                    (
                        grain,
                        Spot::Packed {
                            at: g * 512 + 12,
                            len: le32(&m, 8),
                            zlib: true,
                        },
                    )
                } else {
                    (grain, Spot::At(g * 512))
                }
            }
            Map::Vdi {
                map,
                data,
                block,
                extra,
                blocks,
            } => {
                let n = pos / block;
                if n >= blocks {
                    return Some((block, Spot::Zero));
                }
                let e = le32(&self.file_at(map + n * 4, 4)?, 0);
                if e >= 0xffff_fffe {
                    return Some((block, Spot::Zero));
                }
                (block, Spot::At(data + e * (block + extra) + extra))
            }
            Map::Vhd {
                bat,
                block,
                bitmap,
                entries,
            } => {
                let n = pos / block;
                if n >= entries {
                    return Some((block, Spot::Zero));
                }
                let e = be32(&self.file_at(bat + n * 4, 4)?, 0);
                if e == 0xffff_ffff {
                    return Some((block, Spot::Zero));
                }
                (block, Spot::At(e * 512 + bitmap))
            }
            Map::Vhdx { bat, block, chunk } => {
                let n = pos / block;
                let e = le64(&self.file_at(bat + (n + n / chunk) * 8, 8)?, 0);
                // Fully or partly present; anything else reads as zeros.
                if matches!(e & 7, 6 | 7) {
                    (block, Spot::At((e >> 20) << 20))
                } else {
                    (block, Spot::Zero)
                }
            }
            Map::Closed(_) => return None,
        })
    }

    /// `n` bytes of the disk from `pos`: what no block holds reads as zeros.
    fn read(&self, pos: u64, n: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; n];
        let mut done = 0usize;
        while done < n {
            let p = pos + done as u64;
            if p >= self.size {
                break;
            }
            let (block, spot) = self.spot(p)?;
            let inside = p % block;
            let take = (block - inside).min((n - done) as u64).min(self.size - p) as usize;
            let dst = &mut out[done..done + take];
            match spot {
                Spot::Zero => {}
                Spot::At(at) => {
                    if !read_at(self.file, at + inside, dst) {
                        return None;
                    }
                }
                Spot::Packed { at, len, zlib } => {
                    let len = len.min(MOST_READ).min(self.len.saturating_sub(at));
                    let raw = self.file_at(at, len as usize)?;
                    let mut whole = Vec::new();
                    let read = if zlib {
                        flate2::read::ZlibDecoder::new(&raw[..])
                            .take(block)
                            .read_to_end(&mut whole)
                    } else {
                        flate2::read::DeflateDecoder::new(&raw[..])
                            .take(block)
                            .read_to_end(&mut whole)
                    };
                    read.ok()?;
                    let got = whole.get(inside as usize..).unwrap_or_default();
                    let k = got.len().min(take);
                    dst[..k].copy_from_slice(&got[..k]);
                }
            }
            done += take;
        }
        Some(out)
    }
}

/// What the image says about itself, row by row.
type Facts = Vec<(&'static str, String)>;

/// A size, and its bytes counted when it is over a kilobyte.
pub(crate) fn sized(n: u64) -> String {
    if n >= 1024 {
        format!("{} ({} bytes)", bytes(n), grouped(n))
    } else {
        format!("{n} bytes")
    }
}

/// How much of the disk the file holds.
fn share(part: u64, of: u64) -> String {
    if of == 0 {
        return bytes(part);
    }
    let p = part as f64 * 100.0 / of as f64;
    let p = if p > 0.0 && p < 1.0 {
        "under 1%".to_owned()
    } else {
        format!("{p:.0}%")
    };
    format!("{} ({p} of the disk)", bytes(part))
}

/// A disk image's sheets: what it is, its partitions, and its snapshots or
/// the files it is made of.
pub(crate) fn disk(file: &File, len: u64) -> Result<Flow, String> {
    let mut head = vec![0u8; len.min(4096) as usize];
    if !read_at(file, 0, &mut head) {
        return Err("cut short".into());
    }
    let mut facts = Facts::new();
    let mut more = Vec::new();
    let raw = |size: u64, base: u64| Image {
        file,
        len,
        map: Map::Raw(base),
        size,
    };
    let (img, layered) = if head.starts_with(b"QFI\xfb") {
        qcow(file, len, &mut facts, &mut more)?
    } else if head.starts_with(b"KDMV") {
        vmdk(file, len, &head, &mut facts)?
    } else if head.starts_with(b"# Disk DescriptorFile") {
        let text = String::from_utf8_lossy(&head);
        let d = Descriptor::read(&text);
        let size = d.extents.iter().map(|e| e.1).sum::<u64>() * 512;
        d.facts(size, len, &mut facts);
        if let Some(s) = d.extents_sheet() {
            more.push(s);
        }
        (
            Image {
                file,
                len,
                map: Map::Closed("not read: the disk is in the files it names"),
                size,
            },
            false,
        )
    } else if le32(&head, 0x40) == 0xbeda_107f {
        vdi(file, len, &head, &mut facts)?
    } else if head.starts_with(b"vhdxfile") {
        vhdx(file, len, &mut facts)?
    } else if head.starts_with(b"conectix") {
        vhd(file, len, &head, &mut facts)?
    } else {
        let mut tail = [0u8; 512];
        if len > 1024 && read_at(file, len - 512, &mut tail) && tail.starts_with(b"conectix") {
            vhd(file, len, &tail, &mut facts)?
        } else {
            facts.push(("Format", "Raw disk image".into()));
            facts.push(("Disk size", sized(len)));
            (raw(len, 0), false)
        }
    };
    let mut blocks = Vec::new();
    let parts = match img.map {
        Map::Closed(why) => Err(why.to_owned()),
        _ => partitions(&img),
    };
    match parts {
        Ok((table, parts)) => {
            facts.push(("Partitions", table));
            blocks.push(partitions_sheet(&parts));
        }
        Err(_)
            if matches!(img.map, Map::Raw(0))
                && facts.first().is_some_and(|f| f.1 == "Raw disk image") =>
        {
            return Err("not a disk image".into());
        }
        Err(why) if layered => {
            facts.push((
                "Partitions",
                format!("{why} in this layer; the rest is in its backing file"),
            ));
        }
        Err(why) => facts.push(("Partitions", why)),
    }
    blocks.insert(0, facts_sheet(facts));
    blocks.extend(more);
    Ok(Flow {
        blocks: blocks.into_iter().map(Block::Sheet).collect(),
        cut: false,
    }
    .bounded())
}

fn facts_sheet(facts: Facts) -> Sheet {
    crate::listing::facts_sheet("Disk", facts)
}

/// A QEMU copy-on-write image: its header, the extensions after it, its
/// backing file and its snapshots.
fn qcow<'a>(
    file: &'a File,
    len: u64,
    facts: &mut Facts,
    more: &mut Vec<Sheet>,
) -> Result<(Image<'a>, bool), String> {
    let mut h = vec![0u8; len.min(64 << 10) as usize];
    if !read_at(file, 0, &mut h) {
        return Err("cut short".into());
    }
    let version = be32(&h, 4);
    let size = be64(&h, 24);
    facts.push(("Format", format!("QEMU copy-on-write, version {version}")));
    facts.push(("Disk size", sized(size)));
    facts.push(("File size", share(len, size)));
    if version < 2 {
        let img = Image {
            file,
            len,
            map: Map::Closed("not read in a version 1 image"),
            size,
        };
        return Ok((img, false));
    }
    let bits = be32(&h, 20) as u32;
    if !(9..=21).contains(&bits) {
        return Err("not a qcow2 image".into());
    }
    let crypt = be32(&h, 32);
    let (incompatible, header_len, zstd) = if version >= 3 {
        let header_len = be32(&h, 100) as usize;
        (
            be64(&h, 72),
            header_len,
            header_len > 104 && h.get(104) == Some(&1),
        )
    } else {
        (0, 72, false)
    };
    facts.push(("Cluster size", bytes(1 << bits)));
    // Header extensions: type, length, data padded to eight bytes.
    let (mut format, mut data_file, mut bitmaps) = (String::new(), String::new(), 0);
    let mut at = header_len;
    while at + 8 <= h.len() {
        let (kind, n) = (be32(&h, at), be32(&h, at + 4) as usize);
        let body = h.get(at + 8..at + 8 + n).unwrap_or_default();
        match kind {
            0 => break,
            0xe279_2aca => format = field(body),
            0x4441_5441 => data_file = field(body),
            0x2385_2875 => bitmaps = be32(body, 0),
            _ => {}
        }
        at += 8 + n.div_ceil(8) * 8;
    }
    let (backing_at, backing_len) = (be64(&h, 8), be32(&h, 16));
    let mut backing = String::new();
    if backing_at > 0 && (1..1024).contains(&backing_len) {
        let mut b = vec![0u8; backing_len as usize];
        if read_at(file, backing_at, &mut b) {
            backing = String::from_utf8_lossy(&b).into_owned();
        }
    }
    let layered = !backing.is_empty();
    if layered {
        let format = if format.is_empty() {
            String::new()
        } else {
            format!(" ({format})")
        };
        facts.push(("Backing file", format!("{backing}{format}")));
    }
    if !data_file.is_empty() {
        facts.push(("Data file", data_file));
    }
    match crypt {
        1 => facts.push(("Encryption", "AES (QEMU's own, old)".into())),
        2 => facts.push(("Encryption", "LUKS".into())),
        _ => {}
    }
    if zstd {
        facts.push(("Compression", "zstd".into()));
    }
    if incompatible & 2 != 0 {
        facts.push(("State", "marked as damaged".into()));
    } else if incompatible & 1 != 0 {
        facts.push(("State", "not closed cleanly".into()));
    }
    if incompatible & 16 != 0 {
        facts.push(("Subclusters", "32 to a cluster".into()));
    }
    if bitmaps > 0 {
        facts.push(("Dirty bitmaps", grouped(bitmaps)));
    }
    let count = be32(&h, 60);
    if count > 0 {
        facts.push(("Snapshots", grouped(count)));
        more.push(snapshots(file, len, be64(&h, 64), count));
    }
    let map = if crypt != 0 {
        Map::Closed("not read: its contents are encrypted")
    } else if incompatible & 4 != 0 {
        Map::Closed("not read: its data is in another file")
    } else {
        Map::Qcow {
            bits,
            l1: be64(&h, 40),
            l1_size: be32(&h, 36),
            entry: if incompatible & 16 != 0 { 16 } else { 8 },
            zstd,
        }
    };
    Ok((
        Image {
            file,
            len,
            map,
            size,
        },
        layered,
    ))
}

/// A qcow2 image's snapshot table, entry by entry.
fn snapshots(file: &File, len: u64, mut at: u64, count: u64) -> Sheet {
    let mut rows = Vec::new();
    for _ in 0..count.min(ROWS as u64) {
        let mut h = [0u8; 40];
        if at + 40 > len || !read_at(file, at, &mut h) {
            break;
        }
        let (extra, id_len, name_len) = (be32(&h, 36), be16(&h, 12), be16(&h, 14));
        let mut rest = vec![0u8; (extra + id_len + name_len).min(1 << 20) as usize];
        if !read_at(file, at + 40, &mut rest) {
            break;
        }
        let id = String::from_utf8_lossy(
            rest.get(extra as usize..(extra + id_len) as usize)
                .unwrap_or_default(),
        );
        let name =
            String::from_utf8_lossy(rest.get((extra + id_len) as usize..).unwrap_or_default());
        let clock = be64(&h, 24) / 1_000_000_000;
        let state = if extra >= 8 {
            be64(&rest, 0)
        } else {
            be32(&h, 32)
        };
        rows.push(GridRow {
            cells: vec![
                cell(id.into_owned(), false),
                cell(name.into_owned(), false),
                cell(unix_time(be32(&h, 16) as i64), false),
                cell(
                    format!("{}:{:02}:{:02}", clock / 3600, clock / 60 % 60, clock % 60),
                    true,
                ),
                cell(
                    if state > 0 {
                        bytes(state)
                    } else {
                        String::new()
                    },
                    true,
                ),
            ],
        });
        at = (at + 40 + extra + id_len + name_len).div_ceil(8) * 8;
    }
    let widths = vec![4.0, width_of(&rows, 1, 10, 40), 10.0, 8.0, 8.0];
    let cut = (rows.len() as u64) < count;
    let name = if count == 1 {
        "1 snapshot".into()
    } else {
        format!("{} snapshots", grouped(count))
    };
    sheet(
        name,
        &["ID", "Name", "Taken", "VM clock", "Saved state"],
        widths,
        rows,
        cut,
    )
}

/// What a VMware descriptor says: its settings and the files it is made of.
struct Descriptor {
    keys: Vec<(String, String)>,
    /// Access, sectors, kind, file.
    extents: Vec<(String, u64, String, String)>,
}

impl Descriptor {
    fn read(text: &str) -> Self {
        let mut keys = Vec::new();
        let mut extents = Vec::new();
        for line in text.lines().map(str::trim) {
            let line = line.trim_end_matches('\0');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(access) = ["RW ", "RDONLY ", "NOACCESS "]
                .iter()
                .find(|a| line.starts_with(**a))
            {
                let mut words = line.split_whitespace();
                let _ = words.next();
                let sectors = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let kind = words.next().unwrap_or("").to_owned();
                let name = line.split('"').nth(1).unwrap_or("").to_owned();
                extents.push((access.trim().to_owned(), sectors, kind, name));
            } else if let Some((k, v)) = line.split_once('=') {
                keys.push((k.trim().to_owned(), v.trim().trim_matches('"').to_owned()));
            }
        }
        Descriptor { keys, extents }
    }

    fn get(&self, key: &str) -> &str {
        self.keys
            .iter()
            .find(|(k, _)| k == key)
            .map_or("", |(_, v)| v.as_str())
    }

    fn facts(&self, size: u64, len: u64, facts: &mut Facts) {
        let kind = self.get("createType");
        let said = match kind {
            "monolithicSparse" => "one growing file",
            "monolithicFlat" => "one file, allocated in full",
            "twoGbMaxExtentSparse" => "growing, in pieces of 2 GB",
            "twoGbMaxExtentFlat" => "allocated in full, in pieces of 2 GB",
            "streamOptimized" => "compressed, for moving",
            "vmfs" | "vmfsPreallocated" | "vmfsEagerZeroedThick" => "ESXi, allocated in full",
            "vmfsSparse" | "vmfsThin" | "seSparse" => "ESXi, growing",
            "fullDevice"
            | "partitionedDevice"
            | "vmfsRaw"
            | "vmfsRawDeviceMap"
            | "vmfsPassthroughRawDeviceMap" => "a physical disk",
            other => other,
        };
        facts.push((
            "Format",
            if said.is_empty() {
                "VMware virtual disk".into()
            } else {
                format!("VMware virtual disk ({said})")
            },
        ));
        facts.push(("Disk size", sized(size)));
        facts.push(("File size", share(len, size)));
        let adapter = match self.get("ddb.adapterType") {
            "ide" => "IDE",
            "lsilogic" => "LSI Logic SCSI",
            "buslogic" => "BusLogic SCSI",
            "pvscsi" => "VMware paravirtual SCSI",
            "legacyESX" => "ESX legacy",
            other => other,
        };
        if !adapter.is_empty() {
            facts.push(("Adapter", adapter.to_owned()));
        }
        let hw = self.get("ddb.virtualHWVersion");
        if !hw.is_empty() {
            facts.push(("Hardware version", hw.to_owned()));
        }
        let parent = self.get("parentFileNameHint");
        if !parent.is_empty() && self.get("parentCID") != "ffffffff" {
            facts.push(("Parent", parent.to_owned()));
        }
    }

    /// The files a descriptor names, when it is more than the one it is in.
    fn extents_sheet(&self) -> Option<Sheet> {
        if self.extents.is_empty() {
            return None;
        }
        let rows: Vec<GridRow> = self
            .extents
            .iter()
            .take(ROWS)
            .map(|(access, sectors, kind, name)| GridRow {
                cells: vec![
                    cell(name.clone(), false),
                    cell(bytes(sectors * 512), true),
                    cell(kind.clone(), false),
                    cell(access.clone(), false),
                ],
            })
            .collect();
        let n = self.extents.len() as u64;
        let name = if n == 1 {
            "1 file".into()
        } else {
            format!("{} files", grouped(n))
        };
        let widths = vec![width_of(&rows, 0, 12, 50), 8.0, 8.0, 8.0];
        Some(sheet(
            name,
            &["File", "Size", "Kind", "Access"],
            widths,
            rows,
            n > ROWS as u64,
        ))
    }
}

/// A VMware sparse disk: its header, the descriptor inside it, and the
/// footer a stream-optimised one keeps its directory's place in.
fn vmdk<'a>(
    file: &'a File,
    len: u64,
    head: &[u8],
    facts: &mut Facts,
) -> Result<(Image<'a>, bool), String> {
    let mut h = head.get(..512).ok_or("cut short")?.to_vec();
    if le64(&h, 56) == u64::MAX && len > 1536 {
        let mut footer = vec![0u8; 512];
        if read_at(file, len - 1024, &mut footer) && footer.starts_with(b"KDMV") {
            h = footer;
        }
    }
    let (flags, capacity, grain) = (le32(&h, 8), le64(&h, 12), le64(&h, 20));
    let (desc_at, desc_len, per_gt, gd) = (le64(&h, 28), le64(&h, 36), le32(&h, 44), le64(&h, 56));
    if !grain.is_power_of_two() || per_gt == 0 {
        return Err("not a VMware disk".into());
    }
    let mut text = String::new();
    if desc_at > 0 && desc_len > 0 {
        let mut d = vec![0u8; (desc_len * 512).min(64 << 10) as usize];
        if read_at(file, desc_at * 512, &mut d) {
            text = String::from_utf8_lossy(&d).into_owned();
        }
    }
    let d = Descriptor::read(&text);
    let size = capacity * 512;
    d.facts(size, len, facts);
    facts.push(("Grain size", bytes(grain * 512)));
    let packed = flags & (1 << 16) != 0;
    if packed {
        facts.push(("Compression", "deflate".into()));
    }
    if h.get(72).is_some_and(|&u| u != 0) {
        facts.push(("State", "not closed cleanly".into()));
    }
    let layered = !d.get("parentFileNameHint").is_empty();
    let map = if gd == 0 || gd == u64::MAX {
        Map::Closed("not read: its grain directory is not found")
    } else {
        Map::Vmdk {
            grain: grain * 512,
            gd: gd * 512,
            per_gt,
            packed,
        }
    };
    Ok((
        Image {
            file,
            len,
            map,
            size,
        },
        layered,
    ))
}

/// A VirtualBox disk image: its header, version 1's.
fn vdi<'a>(
    file: &'a File,
    len: u64,
    h: &[u8],
    facts: &mut Facts,
) -> Result<(Image<'a>, bool), String> {
    let version = le32(h, 0x44);
    let kind = match le32(h, 0x4c) {
        1 => "dynamic",
        2 => "fixed",
        3 => "undo",
        4 => "differencing",
        _ => "",
    };
    facts.push((
        "Format",
        format!(
            "VirtualBox disk image {}.{}{}",
            version >> 16,
            version & 0xffff,
            if kind.is_empty() {
                String::new()
            } else {
                format!(" ({kind})")
            }
        ),
    ));
    if version >> 16 != 1 {
        let img = Image {
            file,
            len,
            map: Map::Closed("not read in this version"),
            size: 0,
        };
        return Ok((img, false));
    }
    let (size, block, extra) = (le64(h, 0x170), le32(h, 0x178), le32(h, 0x17c));
    let (blocks, allocated) = (le32(h, 0x180), le32(h, 0x184));
    facts.push(("Disk size", sized(size)));
    facts.push(("File size", share(len, size)));
    facts.push(("Block size", bytes(block)));
    facts.push(("Allocated", share(allocated * block, size)));
    let comment = field(h.get(0x54..0x154).unwrap_or_default());
    if !comment.is_empty() {
        facts.push(("Comment", comment));
    }
    facts.push(("ID", guid(&h[0x188..])));
    let parent = h.get(0x1a8..0x1b8).unwrap_or_default();
    let layered = parent.iter().any(|&b| b != 0);
    if layered {
        facts.push(("Parent", guid(parent)));
    }
    if block == 0 {
        return Err("not a VirtualBox disk".into());
    }
    let map = Map::Vdi {
        map: le32(h, 0x154),
        data: le32(h, 0x158),
        block,
        extra,
        blocks,
    };
    Ok((
        Image {
            file,
            len,
            map,
            size,
        },
        layered,
    ))
}

/// A Virtual PC or Hyper-V disk, by its footer: fixed, its disk the file;
/// dynamic or differencing, through its block table.
fn vhd<'a>(
    file: &'a File,
    len: u64,
    f: &[u8],
    facts: &mut Facts,
) -> Result<(Image<'a>, bool), String> {
    let kind = be32(f, 60);
    let size = be64(f, 48);
    let said = match kind {
        2 => "fixed",
        3 => "dynamic",
        4 => "differencing",
        _ => "",
    };
    facts.push(("Format", format!("Virtual PC / Hyper-V disk (VHD, {said})")));
    facts.push(("Disk size", sized(size)));
    facts.push(("File size", share(len, size)));
    let creator = match &get::<4>(f, 28) {
        b"vpc " => "Virtual PC".to_owned(),
        b"vs  " => "Virtual Server".to_owned(),
        b"win " => "Windows".to_owned(),
        b"qemu" => "QEMU".to_owned(),
        b"vbox" => "VirtualBox".to_owned(),
        b"d2v " => "Disk2vhd".to_owned(),
        b"wa\0\0" => "Windows Azure".to_owned(),
        other => field(other),
    };
    let ver = be32(f, 32);
    let host = match &get::<4>(f, 36) {
        b"Wi2k" => " on Windows",
        b"Mac " => " on a Mac",
        _ => "",
    };
    if !creator.is_empty() {
        facts.push((
            "Made by",
            format!("{creator} {}.{}{host}", ver >> 16, ver & 0xffff),
        ));
    }
    let made = be32(f, 24);
    if made > 0 {
        facts.push(("Created", unix_time((made + Y2K) as i64)));
    }
    facts.push(("ID", guid(&f[68..84])));
    if f.get(84).is_some_and(|&s| s != 0) {
        facts.push(("State", "a machine's state saved in it".into()));
    }
    if kind == 2 {
        return Ok((
            Image {
                file,
                len,
                map: Map::Raw(0),
                size,
            },
            false,
        ));
    }
    let at = be64(f, 16);
    let mut d = vec![0u8; 1024];
    if at == u64::MAX || !read_at(file, at, &mut d) || !d.starts_with(b"cxsparse") {
        return Err("its block table is not found".into());
    }
    let (bat, entries, block) = (be64(&d, 16), be32(&d, 28), be32(&d, 32));
    if block == 0 || !block.is_multiple_of(512) {
        return Err("not a VHD".into());
    }
    facts.push(("Block size", bytes(block)));
    let mut table = vec![0u8; (entries * 4).min(MOST_READ) as usize];
    if read_at(file, bat, &mut table) {
        let used = table
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|e| **e != [0xff; 4])
            .count() as u64;
        facts.push(("Allocated", share(used * block, size)));
    }
    let layered = kind == 4;
    if layered {
        let parent = utf16(&d[64..576], true);
        if !parent.is_empty() {
            facts.push(("Parent", parent));
        }
    }
    let bitmap = (block / 512).div_ceil(8).div_ceil(512) * 512;
    Ok((
        Image {
            file,
            len,
            map: Map::Vhd {
                bat,
                block,
                bitmap,
                entries,
            },
            size,
        },
        layered,
    ))
}

/// A Hyper-V VHDX: the newer of its two headers, its region table, and the
/// metadata that says what the disk is.
fn vhdx<'a>(file: &'a File, len: u64, facts: &mut Facts) -> Result<(Image<'a>, bool), String> {
    let mut creator = vec![0u8; 512];
    read_at(file, 8, &mut creator);
    let mut newest: Option<Vec<u8>> = None;
    for at in [64u64 << 10, 128 << 10] {
        let mut h = vec![0u8; 80];
        if read_at(file, at, &mut h)
            && h.starts_with(b"head")
            && newest.as_ref().is_none_or(|n| le64(&h, 8) > le64(n, 8))
        {
            newest = Some(h);
        }
    }
    let mut regions = vec![0u8; 64 << 10];
    if !read_at(file, 192 << 10, &mut regions) || !regions.starts_with(b"regi") {
        return Err("its region table is not found".into());
    }
    let (mut bat, mut meta, mut meta_len) = (0, 0, 0);
    for i in 0..le32(&regions, 8).min(2047) as usize {
        let e = &regions[16 + i * 32..48 + i * 32];
        match guid(e).as_str() {
            "2DC27766-F623-4200-9D64-115E9BFD4A08" => bat = le64(e, 16),
            "8B7CA206-4790-4B9A-B8FE-575F050F886E" => (meta, meta_len) = (le64(e, 16), le32(e, 24)),
            _ => {}
        }
    }
    let mut m = vec![0u8; meta_len.min(MOST_READ) as usize];
    if meta == 0 || !read_at(file, meta, &mut m) || !m.starts_with(b"metadata") {
        return Err("its metadata is not found".into());
    }
    let (mut block, mut fixed, mut has_parent, mut size, mut id) =
        (0, false, false, 0, String::new());
    let (mut logical, mut physical, mut parent) = (512, 0, String::new());
    for i in 0..le16(&m, 10).min(2047) as usize {
        let e = m.get(32 + i * 32..64 + i * 32).unwrap_or_default();
        let (at, n) = (le32(e, 16) as usize, le32(e, 20) as usize);
        let item = m.get(at..at + n).unwrap_or_default();
        match guid(e).as_str() {
            "CAA16737-FA36-4D43-B3B6-33F0AA44E76B" => {
                block = le32(item, 0);
                let flags = le32(item, 4);
                (fixed, has_parent) = (flags & 1 != 0, flags & 2 != 0);
            }
            "2FA54224-CD1B-4876-B211-5DBED83BF4B8" => size = le64(item, 0),
            "BECA12AB-B2E6-4523-93EF-C309E000C746" => id = guid(item),
            "8141BF1D-A96F-4709-BA47-F233A8FAAB5F" => logical = le32(item, 0),
            "CDA348C7-445D-4471-9CC9-E9885251C556" => physical = le32(item, 0),
            "A8D35F2D-B30B-454D-ABF7-D3D84834AB0C" => parent = locator(item),
            _ => {}
        }
    }
    let said = if has_parent {
        "differencing"
    } else if fixed {
        "fixed"
    } else {
        "dynamic"
    };
    facts.push(("Format", format!("Hyper-V disk (VHDX, {said})")));
    facts.push(("Disk size", sized(size)));
    facts.push(("File size", share(len, size)));
    if block == 0 || logical == 0 {
        return Err("not a VHDX".into());
    }
    facts.push(("Block size", bytes(block)));
    facts.push((
        "Sector size",
        if physical > 0 && physical != logical {
            format!("{} logical, {} physical", bytes(logical), bytes(physical))
        } else {
            bytes(logical)
        },
    ));
    let chunk = ((1u64 << 23).saturating_mul(logical) / block).max(1);
    let payload = size.div_ceil(block);
    let bat_bytes = payload
        .saturating_add(payload / chunk)
        .saturating_add(1)
        .saturating_mul(8)
        .min(MOST_READ) as usize;
    let mut table = vec![0u8; bat_bytes];
    if read_at(file, bat, &mut table) || {
        table.truncate((len.saturating_sub(bat)) as usize);
        read_at(file, bat, &mut table)
    } {
        let max_entries = (table.len() / 8) as u64;
        let mut used = 0u64;
        for n in 0..payload {
            let idx = n.saturating_add(n / chunk);
            if idx >= max_entries {
                break;
            }
            if matches!(le64(&table, (idx * 8) as usize) & 7, 6 | 7) {
                used += 1;
            }
        }
        facts.push(("Allocated", share(used.saturating_mul(block), size)));
    }
    let made = utf16(&creator, false);
    if !made.is_empty() {
        facts.push(("Made by", made));
    }
    if !id.is_empty() {
        facts.push(("ID", id));
    }
    if !parent.is_empty() {
        facts.push(("Parent", parent));
    }
    if newest
        .as_ref()
        .is_some_and(|h| h[48..64].iter().any(|&b| b != 0))
    {
        facts.push((
            "State",
            "not closed cleanly: its log is still to be replayed".into(),
        ));
    }
    Ok((
        Image {
            file,
            len,
            map: Map::Vhdx { bat, block, chunk },
            size,
        },
        has_parent,
    ))
}

/// A VHDX parent locator's path: the relative one, else the absolute.
fn locator(item: &[u8]) -> String {
    let mut found: Vec<(String, String)> = Vec::new();
    for i in 0..le16(item, 18).min(64) as usize {
        let e = item.get(20 + i * 12..32 + i * 12).unwrap_or_default();
        let (k, v) = (le32(e, 0) as usize, le32(e, 4) as usize);
        let (kl, vl) = (le16(e, 8) as usize, le16(e, 10) as usize);
        let key = utf16(item.get(k..k + kl).unwrap_or_default(), false);
        let value = utf16(item.get(v..v + vl).unwrap_or_default(), false);
        found.push((key, value));
    }
    ["relative_path", "absolute_win32_path", "volume_path"]
        .iter()
        .find_map(|want| {
            found
                .iter()
                .find(|(k, _)| k == want)
                .map(|(_, v)| v.clone())
        })
        .unwrap_or_default()
}

struct Part {
    number: String,
    kind: String,
    name: String,
    start: u64,
    size: u64,
    fs: Option<(String, String)>,
}

/// The disk's partitions, by its GPT, else its MBR, else the file system
/// the whole disk is; and how the table is said.
fn partitions(img: &Image) -> Result<(String, Vec<Part>), String> {
    let first = img.read(0, 4096).ok_or("not read")?;
    for sector in [512u64, 4096] {
        let h = img.read(sector, 512).ok_or("not read")?;
        if h.starts_with(b"EFI PART") {
            return gpt(img, sector, &h);
        }
    }
    if let Some(fs) = filesystem(img, 0) {
        let whole = Part {
            number: String::new(),
            kind: "The whole disk".into(),
            name: String::new(),
            start: 0,
            size: img.size,
            fs: Some(fs),
        };
        return Ok(("none: the disk is one file system".into(), vec![whole]));
    }
    if first[510..512] != [0x55, 0xaa] {
        return Err(if first.iter().all(|&b| b == 0) {
            "none found".into()
        } else {
            "no partition table".into()
        });
    }
    let mut parts = Vec::new();
    for i in 0..4 {
        let e = &first[446 + i * 16..462 + i * 16];
        if e[0] & 0x7f != 0 {
            return Err("no partition table".into());
        }
        let kind = e[4];
        if kind == 0 {
            continue;
        }
        let (lba, count) = (le32(e, 8), le32(e, 12));
        parts.push(Part {
            number: (i + 1).to_string(),
            kind: mbr_kind(kind),
            name: String::new(),
            start: lba * 512,
            size: count * 512,
            fs: None,
        });
        if matches!(kind, 0x05 | 0x0f | 0x85) {
            logical(img, lba, &mut parts);
        }
    }
    for p in &mut parts {
        if !p.kind.starts_with("Extended") {
            p.fs = filesystem(img, p.start);
        }
    }
    let id = le32(&first, 440);
    let n = parts.len();
    let mut said = format!("MBR, {n} partition{}", if n == 1 { "" } else { "s" });
    if id != 0 {
        said.push_str(&format!(" · disk 0x{id:08X}"));
    }
    Ok((said, parts))
}

/// An MBR's logical partitions, down the chain of boot records in its
/// extended one.
fn logical(img: &Image, base: u64, parts: &mut Vec<Part>) {
    let mut at = base;
    for n in 5..5 + MOST_PARTITIONS {
        let Some(s) = img.read(at * 512, 512) else {
            return;
        };
        if s[510..512] != [0x55, 0xaa] {
            return;
        }
        let (e, next) = (&s[446..462], &s[462..478]);
        if e[4] != 0 {
            parts.push(Part {
                number: n.to_string(),
                kind: mbr_kind(e[4]),
                name: String::new(),
                start: (at + le32(e, 8)) * 512,
                size: le32(e, 12) * 512,
                fs: None,
            });
        }
        if next[4] == 0 || le32(next, 8) == 0 {
            return;
        }
        at = base + le32(next, 8);
    }
}

fn gpt(img: &Image, sector: u64, h: &[u8]) -> Result<(String, Vec<Part>), String> {
    let (table, count, size) = (le64(h, 72), le32(h, 80), le32(h, 84));
    if !(128..=4096).contains(&size) {
        return Err("a damaged GPT".into());
    }
    let count = count.min(MOST_PARTITIONS as u64);
    let entries = img
        .read(table * sector, (count * size) as usize)
        .ok_or("not read")?;
    let mut parts = Vec::new();
    for (i, e) in entries.chunks_exact(size as usize).enumerate() {
        if e[..16].iter().all(|&b| b == 0) {
            continue;
        }
        let (first, last) = (le64(e, 32), le64(e, 40));
        let kind = guid(e);
        let known = GPT_KINDS
            .iter()
            .find(|(g, _)| *g == kind)
            .map(|(_, n)| (*n).to_owned());
        parts.push(Part {
            number: (i + 1).to_string(),
            kind: known.unwrap_or(kind),
            name: utf16(&e[56..128], false),
            start: first * sector,
            size: (last + 1).saturating_sub(first) * sector,
            fs: filesystem(img, first * sector),
        });
    }
    let n = parts.len();
    Ok((
        format!(
            "GPT, {n} partition{} · disk {}",
            if n == 1 { "" } else { "s" },
            guid(&h[56..72])
        ),
        parts,
    ))
}

const GPT_KINDS: &[(&str, &str)] = &[
    ("C12A7328-F81F-11D2-BA4B-00A0C93EC93B", "EFI system"),
    ("21686148-6449-6E6F-744E-656564454649", "BIOS boot"),
    ("E3C9E316-0B5C-4DB8-817D-F92DF00215AE", "Microsoft reserved"),
    (
        "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7",
        "Microsoft basic data",
    ),
    ("DE94BBA4-06D1-4D40-A16A-BFD50179D6AC", "Windows recovery"),
    (
        "5808C8AA-7E8F-42E0-85D2-E1E90434CFB3",
        "Windows LDM metadata",
    ),
    ("AF9B60A0-1431-4F62-BC68-3311714A69AD", "Windows LDM data"),
    (
        "E75CAF8F-F680-4CEE-AFA3-B001E56EFC2D",
        "Windows Storage Spaces",
    ),
    ("0FC63DAF-8483-4772-8E79-3D69D8477DE4", "Linux file system"),
    (
        "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709",
        "Linux root (x86-64)",
    ),
    ("44479540-F297-41B2-9AF7-D131D5F0458A", "Linux root (x86)"),
    ("B921B045-1DF0-41C3-AF44-4C6F280D3FAE", "Linux root (ARM64)"),
    ("69DAD710-2CE4-4E3C-B16C-21A1D49ABED3", "Linux root (ARM)"),
    ("933AC7E1-2EB4-4F13-B844-0E14E2AEF915", "Linux home"),
    ("3B8F8425-20E0-4F3B-907F-1A25A76F98E8", "Linux server data"),
    (
        "BC13C2FF-59E6-4262-A352-B275FD6F7172",
        "Linux extended boot",
    ),
    ("0657FD6D-A4AB-43C4-84E5-0933C84B4F4F", "Linux swap"),
    ("E6D6D379-F507-44C2-A23C-238F2A3DF928", "Linux LVM"),
    ("A19D880F-05FC-4D3B-A006-743F0F84911E", "Linux RAID"),
    ("CA7D7CCB-63ED-4C53-861C-1742536059CC", "Linux LUKS"),
    ("8DA63339-0007-60C0-C436-083AC8230908", "Linux reserved"),
    ("48465300-0000-11AA-AA11-00306543ECAC", "Apple HFS+"),
    ("7C3457EF-0000-11AA-AA11-00306543ECAC", "Apple APFS"),
    ("426F6F74-0000-11AA-AA11-00306543ECAC", "Apple boot"),
    ("5265636F-7665-11AA-AA11-00306543ECAC", "Apple recovery"),
    ("516E7CB4-6ECF-11D6-8FF8-00022D09712B", "FreeBSD data"),
    ("83BD6B9D-7F41-11DC-BE0B-001560B84F0F", "FreeBSD boot"),
    ("516E7CB5-6ECF-11D6-8FF8-00022D09712B", "FreeBSD swap"),
    ("516E7CB6-6ECF-11D6-8FF8-00022D09712B", "FreeBSD UFS"),
    ("516E7CBA-6ECF-11D6-8FF8-00022D09712B", "FreeBSD ZFS"),
    ("6A898CC3-1DD2-11B2-99A6-080020736631", "ZFS"),
    ("FE3A2A5D-4F32-41A7-B725-ACCC3285A309", "ChromeOS kernel"),
    ("3CB8E202-3B7E-47DD-8A3C-7FF2A13CFCEC", "ChromeOS root"),
];

fn mbr_kind(t: u8) -> String {
    let said = match t {
        0x01 => "FAT12",
        0x04 | 0x06 | 0x0e => "FAT16",
        0x05 | 0x0f | 0x85 => "Extended",
        0x07 => "NTFS or exFAT",
        0x0b | 0x0c => "FAT32",
        0x11 | 0x14 | 0x16 | 0x1b | 0x1c | 0x1e => "Hidden FAT",
        0x17 => "Hidden NTFS",
        0x27 => "Windows recovery",
        0x42 => "Windows dynamic",
        0x82 => "Linux swap",
        0x83 => "Linux",
        0x8e => "Linux LVM",
        0xa5 => "FreeBSD",
        0xa6 => "OpenBSD",
        0xa9 => "NetBSD",
        0xaf => "Apple HFS",
        0xbf => "Solaris",
        0xee => "GPT protective",
        0xef => "EFI system",
        0xfd => "Linux RAID",
        _ => return format!("Type {t:02X}"),
    };
    said.to_owned()
}

/// The file system that starts at `at`, by the mark each one leaves where
/// it begins, and the name it was given where that is near.
fn filesystem(img: &Image, at: u64) -> Option<(String, String)> {
    let b = img.read(at, 4096)?;
    let fs = |kind: &str, label: String| Some((kind.to_owned(), label));
    match &b[3..11] {
        b"NTFS    " => return fs("NTFS", String::new()),
        b"EXFAT   " => return fs("exFAT", String::new()),
        b"-FVE-FS-" => return fs("BitLocker (encrypted)", String::new()),
        _ if &b[3..7] == b"ReFS" => return fs("ReFS", String::new()),
        _ => {}
    }
    let boot = b[510..512] == [0x55, 0xaa];
    let fat_label = |r: std::ops::Range<usize>| {
        let l = field(&b[r]);
        if l == "NO NAME" { String::new() } else { l }
    };
    if boot && &b[0x52..0x5a] == b"FAT32   " {
        return fs("FAT32", fat_label(0x47..0x52));
    }
    if boot && matches!(&b[0x36..0x3b], b"FAT12" | b"FAT16" | b"FAT  ") {
        let kind = if &b[0x36..0x3b] == b"FAT  " {
            "FAT"
        } else {
            std::str::from_utf8(&b[0x36..0x3b]).unwrap_or("FAT")
        };
        return fs(kind, fat_label(0x2b..0x36));
    }
    if b.starts_with(b"XFSB") {
        return fs("XFS", field(&b[0x6c..0x78]));
    }
    if b.starts_with(b"LUKS\xba\xbe") {
        let v = be16(&b, 6);
        let label = if v == 2 {
            field(&b[24..72])
        } else {
            String::new()
        };
        return fs(&format!("LUKS{v} (encrypted)"), label);
    }
    if b.starts_with(b"hsqs") {
        return fs("SquashFS", String::new());
    }
    if &b[32..36] == b"NXSB" {
        return fs("APFS", String::new());
    }
    if &b[512..520] == b"LABELONE" && &b[536..544] == b"LVM2 001" {
        return fs("LVM physical volume", String::new());
    }
    let sb = &b[1024..2048];
    if le16(sb, 0x38) == 0xef53 {
        let (compat, incompat) = (le32(sb, 0x5c), le32(sb, 0x60));
        let kind = if incompat & (0x40 | 0x80 | 0x200) != 0 {
            "ext4"
        } else if compat & 4 != 0 {
            "ext3"
        } else {
            "ext2"
        };
        return fs(kind, field(&sb[0x78..0x88]));
    }
    if matches!(&sb[..2], b"H+" | b"HX") {
        return fs("HFS+", String::new());
    }
    if le32(sb, 0) == 0xf2f5_2010 {
        return fs("F2FS", String::new());
    }
    if &b[4086..4096] == b"SWAPSPACE2" || &b[4086..4096] == b"SWAP-SPACE" {
        return fs("Linux swap", field(&sb[28..44]));
    }
    let btrfs = img.read(at + 0x10000, 4096)?;
    if &btrfs[0x40..0x48] == b"_BHRfS_M" {
        return fs("Btrfs", field(&btrfs[0x12b..0x22b]));
    }
    let iso = img.read(at + 0x8000, 2048)?;
    if &iso[1..6] == b"CD001" {
        return fs("ISO 9660", field(&iso[40..72]));
    }
    None
}

fn partitions_sheet(parts: &[Part]) -> Sheet {
    let named = parts.iter().any(|p| !p.name.is_empty());
    let rows: Vec<GridRow> = parts
        .iter()
        .take(ROWS)
        .map(|p| {
            let (fs, label) = p.fs.clone().unwrap_or_default();
            let mut cells = vec![cell(p.number.clone(), true), cell(p.kind.clone(), false)];
            if named {
                cells.push(cell(p.name.clone(), false));
            }
            cells.extend([
                cell(fs, false),
                cell(label, false),
                cell(bytes(p.start), true),
                cell(bytes(p.size), true),
            ]);
            GridRow { cells }
        })
        .collect();
    let mut heads = vec!["#", "Type"];
    let mut widths = vec![3.0, width_of(&rows, 1, 8, 28)];
    if named {
        heads.push("Name");
        widths.push(width_of(&rows, 2, 6, 28));
    }
    let k = heads.len();
    heads.extend(["File system", "Label", "Start", "Size"]);
    widths.extend([
        width_of(&rows, k, 8, 22),
        width_of(&rows, k + 1, 6, 30),
        8.0,
        8.0,
    ]);
    let n = parts.len() as u64;
    let name = if n == 1 {
        "1 partition".into()
    } else {
        format!("{} partitions", grouped(n))
    };
    sheet(name, &heads, widths, rows, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(flow: &Flow) -> Vec<(String, Vec<Vec<String>>)> {
        flow.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Sheet(s) => Some((
                    s.name.clone(),
                    s.rows
                        .iter()
                        .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
                        .collect(),
                )),
                _ => None,
            })
            .collect()
    }

    fn fact<'a>(sheets: &'a [(String, Vec<Vec<String>>)], key: &str) -> &'a str {
        sheets[0]
            .1
            .iter()
            .find(|r| r[0] == key)
            .map_or("", |r| r[1].as_str())
    }

    fn open(bytes: &[u8], tag: &str) -> Result<Flow, String> {
        let path = std::env::temp_dir().join(format!("scour-disk-{}-{tag}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let file = File::open(&path).unwrap();
        let out = disk(&file, bytes.len() as u64);
        let _ = std::fs::remove_file(&path);
        out
    }

    /// A disk of 1 MiB and 8 KiB: an MBR with one Linux partition at 1 MiB,
    /// and on it an ext4 superblock labelled `kök`.
    fn plain_disk() -> Vec<u8> {
        let mut d = vec![0u8; (1 << 20) + 8192];
        d[440..444].copy_from_slice(&0x1234_abcdu32.to_le_bytes());
        d[446 + 4] = 0x83;
        d[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
        d[446 + 12..446 + 16].copy_from_slice(&16u32.to_le_bytes());
        d[510] = 0x55;
        d[511] = 0xaa;
        let sb = (1 << 20) + 1024;
        d[sb + 0x38..sb + 0x3a].copy_from_slice(&0xef53u16.to_le_bytes());
        d[sb + 0x60] = 0x40;
        d[sb + 0x78..sb + 0x78 + 4].copy_from_slice("kök".as_bytes());
        d
    }

    const PLAIN_ROW: [&str; 6] = ["1", "Linux", "ext4", "kök", "1.0 MB", "8 KB"];

    #[test]
    fn a_raw_disk_is_its_partitions_and_their_file_systems() {
        let s = cells(&open(&plain_disk(), "raw").unwrap());
        assert_eq!(fact(&s, "Format"), "Raw disk image");
        assert_eq!(fact(&s, "Partitions"), "MBR, 1 partition · disk 0x1234ABCD");
        assert_eq!(s[1].0, "1 partition");
        assert_eq!(
            s[1].1[0],
            ["#", "Type", "File system", "Label", "Start", "Size"]
        );
        assert_eq!(s[1].1[1], PLAIN_ROW);
        assert!(open(&[7u8; 8192], "noise").is_err());
    }

    #[test]
    fn a_gpt_names_its_partitions() {
        let mut d = vec![0u8; 64 * 512];
        d[446 + 4] = 0xee;
        d[510] = 0x55;
        d[511] = 0xaa;
        let h = 512;
        d[h..h + 8].copy_from_slice(b"EFI PART");
        d[h + 56..h + 72].copy_from_slice(&[0x11; 16]);
        d[h + 72..h + 80].copy_from_slice(&2u64.to_le_bytes());
        d[h + 80..h + 84].copy_from_slice(&128u32.to_le_bytes());
        d[h + 84..h + 88].copy_from_slice(&128u32.to_le_bytes());
        let e = 1024;
        // EFI system, C12A7328-F81F-11D2-BA4B-00A0C93EC93B, as Windows stores it.
        d[e..e + 16].copy_from_slice(&[
            0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e,
            0xc9, 0x3b,
        ]);
        d[e + 16] = 1;
        d[e + 32..e + 40].copy_from_slice(&40u64.to_le_bytes());
        d[e + 40..e + 48].copy_from_slice(&55u64.to_le_bytes());
        for (i, u) in "EFI".encode_utf16().enumerate() {
            d[e + 56 + i * 2..e + 58 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        let fat = 40 * 512;
        d[fat + 0x47..fat + 0x52].copy_from_slice(b"BOOT       ");
        d[fat + 0x52..fat + 0x5a].copy_from_slice(b"FAT32   ");
        d[fat + 510] = 0x55;
        d[fat + 511] = 0xaa;
        let s = cells(&open(&d, "gpt").unwrap());
        assert_eq!(
            fact(&s, "Partitions"),
            "GPT, 1 partition · disk 11111111-1111-1111-1111-111111111111"
        );
        assert_eq!(
            s[1].1[0],
            ["#", "Type", "Name", "File system", "Label", "Start", "Size"]
        );
        assert_eq!(
            s[1].1[1],
            ["1", "EFI system", "EFI", "FAT32", "BOOT", "20 KB", "8 KB"]
        );
    }

    /// A qcow2 image of the plain disk, its clusters 512 bytes: the MBR's
    /// cluster stored, the superblock's deflated, a backing file and a
    /// snapshot named.
    #[test]
    fn a_qcow2_is_read_through_its_tables() {
        let disk = plain_disk();
        let c = 512usize;
        let mut q = vec![0u8; 7 * c];
        q[..4].copy_from_slice(b"QFI\xfb");
        q[4..8].copy_from_slice(&3u32.to_be_bytes());
        q[20..24].copy_from_slice(&9u32.to_be_bytes());
        q[24..32].copy_from_slice(&(disk.len() as u64).to_be_bytes());
        q[36..40].copy_from_slice(&33u32.to_be_bytes());
        q[40..48].copy_from_slice(&(c as u64).to_be_bytes());
        q[60..64].copy_from_slice(&1u32.to_be_bytes());
        q[64..72].copy_from_slice(&(6 * c as u64).to_be_bytes());
        q[100..104].copy_from_slice(&104u32.to_be_bytes());
        q[104..108].copy_from_slice(&0xe279_2acau32.to_be_bytes());
        q[108..112].copy_from_slice(&5u32.to_be_bytes());
        q[112..117].copy_from_slice(b"qcow2");
        q[128..138].copy_from_slice(b"base.qcow2");
        q[8..16].copy_from_slice(&128u64.to_be_bytes());
        q[16..20].copy_from_slice(&10u32.to_be_bytes());
        // L1: guest clusters 0–63 by the table at cluster 2, 2048–2111 by 4.
        q[c..c + 8].copy_from_slice(&(2 * c as u64).to_be_bytes());
        q[c + 32 * 8..c + 33 * 8].copy_from_slice(&(4 * c as u64).to_be_bytes());
        q[2 * c..2 * c + 8].copy_from_slice(&(3 * c as u64).to_be_bytes());
        q[3 * c..4 * c].copy_from_slice(&disk[..c]);
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut enc, &disk[(1 << 20) + 2 * c..(1 << 20) + 3 * c]).unwrap();
        let packed = enc.finish().unwrap();
        assert!(packed.len() < c);
        let at = 5 * c;
        q[at..at + packed.len()].copy_from_slice(&packed);
        q[4 * c + 2 * 8..4 * c + 3 * 8].copy_from_slice(&((1u64 << 62) | at as u64).to_be_bytes());
        let s = 6 * c;
        q[s + 12..s + 14].copy_from_slice(&1u16.to_be_bytes());
        q[s + 14..s + 16].copy_from_slice(&6u16.to_be_bytes());
        q[s + 16..s + 20].copy_from_slice(&1_764_335_040u32.to_be_bytes());
        q[s + 24..s + 32].copy_from_slice(&3_723_000_000_000u64.to_be_bytes());
        q[s + 40..s + 47].copy_from_slice(b"1before");
        let s = cells(&open(&q, "qcow2").unwrap());
        assert_eq!(fact(&s, "Format"), "QEMU copy-on-write, version 3");
        assert_eq!(fact(&s, "Disk size"), "1.0 MB (1,056,768 bytes)");
        assert_eq!(fact(&s, "Backing file"), "base.qcow2 (qcow2)");
        assert_eq!(s[1].1[1], PLAIN_ROW);
        assert_eq!(s[2].0, "1 snapshot");
        assert_eq!(
            s[2].1[1],
            ["1", "before", "2025-11-28 13:04", "1:02:03", ""]
        );
    }

    #[test]
    fn a_vdi_is_read_through_its_block_map() {
        let disk = plain_disk();
        let block = 4096usize;
        let blocks = disk.len().div_ceil(block);
        let data = 2048usize;
        let mut v = vec![0u8; data + 2 * block];
        v[0x40..0x44].copy_from_slice(&0xbeda_107fu32.to_le_bytes());
        v[0x44..0x48].copy_from_slice(&0x0001_0001u32.to_le_bytes());
        v[0x4c] = 1;
        v[0x54..0x58].copy_from_slice(b"note");
        v[0x154..0x158].copy_from_slice(&512u32.to_le_bytes());
        v[0x158..0x15c].copy_from_slice(&(data as u32).to_le_bytes());
        v[0x170..0x178].copy_from_slice(&(disk.len() as u64).to_le_bytes());
        v[0x178..0x17c].copy_from_slice(&(block as u32).to_le_bytes());
        v[0x180..0x184].copy_from_slice(&(blocks as u32).to_le_bytes());
        v[0x184..0x188].copy_from_slice(&2u32.to_le_bytes());
        for i in 0..blocks {
            let e: u32 = match i {
                0 => 0,
                256 => 1,
                _ => u32::MAX,
            };
            v[512 + i * 4..516 + i * 4].copy_from_slice(&e.to_le_bytes());
        }
        v[data..data + block].copy_from_slice(&disk[..block]);
        v[data + block..].copy_from_slice(&disk[1 << 20..(1 << 20) + block]);
        let s = cells(&open(&v, "vdi").unwrap());
        assert_eq!(fact(&s, "Format"), "VirtualBox disk image 1.1 (dynamic)");
        assert_eq!(fact(&s, "Comment"), "note");
        assert_eq!(fact(&s, "Allocated"), "8 KB (under 1% of the disk)");
        assert_eq!(s[1].1[1], PLAIN_ROW);
    }

    #[test]
    fn a_dynamic_vhd_is_read_through_its_block_table() {
        let disk = plain_disk();
        let block = 4096usize;
        let entries = disk.len().div_ceil(block);
        let mut footer = vec![0u8; 512];
        footer[..8].copy_from_slice(b"conectix");
        footer[16..24].copy_from_slice(&512u64.to_be_bytes());
        footer[24..28].copy_from_slice(&((1_764_335_040 - Y2K) as u32).to_be_bytes());
        footer[28..32].copy_from_slice(b"qemu");
        footer[32..36].copy_from_slice(&0x0005_0003u32.to_be_bytes());
        footer[36..40].copy_from_slice(b"Wi2k");
        footer[48..56].copy_from_slice(&(disk.len() as u64).to_be_bytes());
        footer[60..64].copy_from_slice(&3u32.to_be_bytes());
        let mut v = footer.clone();
        let mut d = vec![0u8; 1024];
        d[..8].copy_from_slice(b"cxsparse");
        d[16..24].copy_from_slice(&1536u64.to_be_bytes());
        d[28..32].copy_from_slice(&(entries as u32).to_be_bytes());
        d[32..36].copy_from_slice(&(block as u32).to_be_bytes());
        v.extend(d);
        let mut bat = vec![0xffu8; entries * 4];
        bat[..4].copy_from_slice(&6u32.to_be_bytes());
        bat[256 * 4..257 * 4].copy_from_slice(&15u32.to_be_bytes());
        v.extend(&bat);
        v.resize(6 * 512 + 512, 0);
        v.extend(&disk[..block]);
        v.resize(15 * 512 + 512, 0);
        v.extend(&disk[1 << 20..(1 << 20) + block]);
        v.extend(footer);
        let s = cells(&open(&v, "vhd").unwrap());
        assert_eq!(
            fact(&s, "Format"),
            "Virtual PC / Hyper-V disk (VHD, dynamic)"
        );
        assert_eq!(fact(&s, "Made by"), "QEMU 5.3 on Windows");
        assert_eq!(fact(&s, "Created"), "2025-11-28 13:04");
        assert_eq!(s[1].1[1], PLAIN_ROW);
    }

    #[test]
    fn a_vmdk_is_read_through_its_grain_tables() {
        let disk = plain_disk();
        let mut v = vec![0u8; 22 * 512];
        v[..4].copy_from_slice(b"KDMV");
        v[4..8].copy_from_slice(&1u32.to_le_bytes());
        v[12..20].copy_from_slice(&(disk.len() as u64 / 512).to_le_bytes());
        v[20..28].copy_from_slice(&8u64.to_le_bytes());
        v[28..36].copy_from_slice(&22u64.to_le_bytes());
        v[36..44].copy_from_slice(&1u64.to_le_bytes());
        v[44..48].copy_from_slice(&512u32.to_le_bytes());
        v[56..64].copy_from_slice(&1u64.to_le_bytes());
        v[512..516].copy_from_slice(&2u32.to_le_bytes());
        v[1024..1028].copy_from_slice(&6u32.to_le_bytes());
        v[1024 + 256 * 4..1024 + 257 * 4].copy_from_slice(&14u32.to_le_bytes());
        v[6 * 512..14 * 512].copy_from_slice(&disk[..4096]);
        v[14 * 512..22 * 512].copy_from_slice(&disk[1 << 20..(1 << 20) + 4096]);
        let mut text = b"# Disk DescriptorFile\nCID=fffffffe\nparentCID=ffffffff\ncreateType=\"monolithicSparse\"\n\nRW 2064 SPARSE \"t.vmdk\"\n\nddb.adapterType = \"lsilogic\"\n".to_vec();
        text.resize(512, 0);
        v.extend(text);
        let s = cells(&open(&v, "vmdk").unwrap());
        assert_eq!(fact(&s, "Format"), "VMware virtual disk (one growing file)");
        assert_eq!(fact(&s, "Adapter"), "LSI Logic SCSI");
        assert_eq!(s[1].1[1], PLAIN_ROW);
    }
}
