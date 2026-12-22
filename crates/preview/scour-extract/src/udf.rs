//! A UDF disc's tree: the anchor at sector 256, the volume's partition and
//! its file set, then each directory's identifiers and each file's entry for
//! its size and date. A partition of the first kind only — a Blu-ray's
//! metadata partition is not read.

use std::collections::HashSet;
use std::fs::File;

use scour_flow::GridRow;

use crate::disk::{le16, le32, le64};
use crate::listing::{read_at, row, unix_time};

/// Rows listed at most.
const MOST_ROWS: usize = scour_flow::MOST_SHEET_ROWS;
/// Blocks read at most, directories and file entries together.
const MOST_READS: usize = 20_000;
/// A directory's bytes read at most.
const MOST_DIRECTORY: u64 = 16 << 20;
const SECTOR: u64 = 2048;

/// What a UDF disc names itself, and its files.
pub(crate) struct Tree {
    pub volume: String,
    pub rows: Vec<GridRow>,
    pub cut: bool,
}

/// The disc's tree, when its volume is one this reads.
pub(crate) fn tree(file: &File, len: u64) -> Option<Tree> {
    let mut anchor = vec![0u8; 512];
    if !read_at(file, 256 * SECTOR, &mut anchor) || le16(&anchor, 0) != 2 {
        return None;
    }
    let (count, first) = (le32(&anchor, 16) / SECTOR, le32(&anchor, 20));
    let mut d = vec![0u8; SECTOR as usize];
    let mut start = None;
    let mut block = SECTOR;
    let mut set = None;
    let mut volume = String::new();
    for i in 0..count.min(64) {
        if !read_at(file, (first + i) * SECTOR, &mut d) {
            break;
        }
        match le16(&d, 0) {
            1 if volume.is_empty() => volume = dstring(&d[24..56]),
            5 => start = start.or(Some(le32(&d, 188))),
            6 => {
                // A partition of the first kind maps its blocks as they lie.
                if d[440] != 1 {
                    return None;
                }
                block = le32(&d, 212);
                set = Some(le32(&d, 252));
                let logical = dstring(&d[84..212]);
                if !logical.is_empty() {
                    volume = logical;
                }
            }
            8 => break,
            _ => {}
        }
    }
    if !(512..=SECTOR * 32).contains(&block) {
        return None;
    }
    let mut udf = Udf {
        file,
        len,
        block,
        start: start?,
        reads: 0,
        rows: Vec::new(),
        cut: false,
        seen: HashSet::new(),
    };
    let set = udf.read(set?)?;
    if le16(&set, 0) != 256 {
        return None;
    }
    let root = le32(&set, 404);
    udf.seen.insert(root);
    let root = udf.entry(root)?;
    udf.directory("", &root, 0);
    Some(Tree {
        volume,
        rows: udf.rows,
        cut: udf.cut,
    })
}

struct Udf<'a> {
    file: &'a File,
    len: u64,
    block: u64,
    /// The partition's first block on the disc.
    start: u64,
    reads: usize,
    rows: Vec<GridRow>,
    cut: bool,
    seen: HashSet<u64>,
}

/// Where a file's bytes are: extents of the partition, or the entry itself.
enum Data {
    Extents(Vec<(u64, u64)>),
    Here(Vec<u8>),
}

/// A file entry: what it is, how large, when changed, where its bytes are.
struct Entry {
    folder: bool,
    size: u64,
    changed: String,
    data: Data,
}

impl Udf<'_> {
    /// The partition's block `n`.
    fn read(&mut self, n: u64) -> Option<Vec<u8>> {
        self.reads += 1;
        let at = (self.start + n) * self.block;
        let mut b = vec![0u8; self.block as usize];
        (at + self.block <= self.len && read_at(self.file, at, &mut b)).then_some(b)
    }

    /// The file entry, plain or extended, at block `n`.
    fn entry(&mut self, n: u64) -> Option<Entry> {
        let b = self.read(n)?;
        let (changed, extended) = match le16(&b, 0) {
            261 => (84, 168),
            266 => (92, 208),
            _ => return None,
        };
        let (attributes, held) = (le32(&b, extended) as usize, le32(&b, extended + 4) as usize);
        let at = extended + 8 + attributes;
        let ads = b.get(at..at.checked_add(held)?)?;
        // An extent's length, its kind in its top two bits taken off, and
        // where it starts.
        let extent = |c: &[u8]| (le32(c, 4), le32(c, 0) & 0x3fff_ffff);
        let data = match le16(&b, 34) & 7 {
            0 => Data::Extents(ads.as_chunks::<8>().0.iter().map(|c| extent(c)).collect()),
            1 => Data::Extents(ads.as_chunks::<16>().0.iter().map(|c| extent(c)).collect()),
            3 => Data::Here(ads.to_vec()),
            _ => Data::Extents(Vec::new()),
        };
        Some(Entry {
            folder: b[27] == 4,
            size: le64(&b, 56),
            changed: timestamp(&b[changed..changed + 12]),
            data,
        })
    }

    /// A directory's bytes, its extents read in order.
    fn bytes(&mut self, e: &Entry) -> Vec<u8> {
        let extents = match &e.data {
            Data::Here(b) => return b.clone(),
            Data::Extents(x) => x,
        };
        let mut out = Vec::new();
        for &(n, size) in extents {
            let at = (self.start + n) * self.block;
            let size = size.min(MOST_DIRECTORY.saturating_sub(out.len() as u64));
            if size == 0 || at + size > self.len {
                break;
            }
            let mut b = vec![0u8; size as usize];
            self.reads += size.div_ceil(self.block) as usize;
            if !read_at(self.file, at, &mut b) {
                break;
            }
            out.extend(b);
        }
        out.truncate(e.size.min(out.len() as u64) as usize);
        out
    }

    fn directory(&mut self, prefix: &str, dir: &Entry, depth: usize) {
        if depth > 32 {
            return;
        }
        let bytes = self.bytes(dir);
        let mut at = 0;
        while at + 38 <= bytes.len() {
            let f = &bytes[at..];
            if le16(f, 0) != 257 {
                break;
            }
            let (traits, named) = (f[18], usize::from(f[19]));
            let n = le32(f, 24);
            let used = usize::from(u16::from_le_bytes([f[36], f[37]]));
            at += (38 + used + named).div_ceil(4) * 4;
            // Deleted, or the way back up.
            if traits & 0x0c != 0 {
                continue;
            }
            if self.rows.len() >= MOST_ROWS || self.reads >= MOST_READS {
                self.cut = true;
                return;
            }
            let name = dchars(f.get(38 + used..38 + used + named).unwrap_or_default());
            let path = format!("{prefix}{name}");
            let entry = self.entry(n);
            let folder = traits & 2 != 0;
            let shown = if folder {
                format!("{path}/")
            } else {
                path.clone()
            };
            let changed = entry
                .as_ref()
                .map_or_else(String::new, |e| e.changed.clone());
            self.rows
                .push(row(&shown, entry.as_ref().map(|e| e.size), changed, folder));
            if let Some(e) = entry.filter(|e| e.folder && self.seen.insert(n)) {
                self.directory(&format!("{path}/"), &e, depth + 1);
                if self.cut {
                    return;
                }
            }
        }
    }
}

/// Characters as UDF packs them: a byte saying how, then Latin-1 or UTF-16.
fn dchars(b: &[u8]) -> String {
    match b.split_first() {
        Some((16, rest)) => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_be_bytes(c))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Some((_, rest)) => rest.iter().map(|&c| char::from(c)).collect(),
        None => String::new(),
    }
}

/// A fixed field of characters, its last byte saying how many it holds.
fn dstring(field: &[u8]) -> String {
    let Some((&used, chars)) = field.split_last() else {
        return String::new();
    };
    dchars(chars.get(..usize::from(used)).unwrap_or(chars))
        .trim()
        .to_owned()
}

/// A UDF timestamp, in UTC: its zone in minutes when it gives one.
fn timestamp(b: &[u8]) -> String {
    let kind = le16(b, 0);
    let year = i64::from(i16::from_le_bytes([b[2], b[3]]));
    let [month, day, hour, minute, second] = [4, 5, 6, 7, 8].map(|i| i64::from(b[i]));
    if year == 0 || month == 0 {
        return String::new();
    }
    // Twelve bits, signed; -2047 says no zone was recorded.
    let zone = ((kind & 0xfff) as i16) << 4 >> 4;
    let zone = if kind >> 12 == 1 && zone != -2047 {
        i64::from(zone)
    } else {
        0
    };
    let days = crate::package::civil(year, month, day);
    unix_time(days * 86_400 + hour * 3600 + minute * 60 + second - zone * 60)
}
