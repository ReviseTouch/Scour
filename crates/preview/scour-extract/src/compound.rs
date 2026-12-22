//! A compound file: the folder of streams older Office, Visio, Publisher and
//! Windows installers write as one file. Its directory is read whole, its
//! streams one at a time, whatever the file's size; a chain that loops or
//! leaves the file ends there.

use std::io::{Read, Seek, SeekFrom};

/// What every compound file starts with.
pub const COMPOUND: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];

/// Sector numbers from here on are marks, not places.
const MARKS: u32 = 0xffff_fffa;
const MOST_ENTRIES: usize = 20_000;
/// A table of sectors longer than this describes no file worth a preview.
const MOST_TABLE: usize = 32 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// A folder of others, not a stream.
    pub folder: bool,
    pub size: u64,
    first: u32,
}

#[derive(Debug)]
pub struct Compound<R> {
    file: R,
    sector: u64,
    small: u64,
    /// Streams shorter than this lie in the small sectors.
    cutoff: u64,
    next: Vec<u32>,
    next_small: Vec<u32>,
    smalls: Vec<u8>,
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn numbers(b: &[u8]) -> impl Iterator<Item = u32> {
    b.as_chunks::<4>().0.iter().map(|x| u32::from_le_bytes(*x))
}

impl<R: Read + Seek> Compound<R> {
    /// None when it is no compound file, or too broken to have a directory.
    pub fn open(mut file: R) -> Option<Compound<R>> {
        let mut head = [0u8; 512];
        file.seek(SeekFrom::Start(0)).ok()?;
        file.read_exact(&mut head).ok()?;
        let (sector, small) = (u16_at(&head, 30)?, u16_at(&head, 32)?);
        if !head.starts_with(&COMPOUND) || !matches!(sector, 9 | 12) || small >= sector {
            return None;
        }
        let mut c = Compound {
            file,
            sector: 1 << sector,
            small: 1 << small,
            cutoff: u64::from(u32_at(&head, 56)?),
            next: Vec::new(),
            next_small: Vec::new(),
            smalls: Vec::new(),
            entries: Vec::new(),
        };
        c.next = c.table(&head)?;
        let directory = c.chain(u32_at(&head, 48)?, MOST_ENTRIES * 128);
        c.entries = directory
            .as_chunks::<128>()
            .0
            .iter()
            .filter_map(|b| entry(b))
            .collect();
        let small_table = c.chain(u32_at(&head, 60)?, MOST_TABLE);
        c.next_small = numbers(&small_table).collect();
        // The root's own stream is where the small sectors are.
        let root = c.entries.first()?.clone();
        let most = usize::try_from(root.size).unwrap_or(0).min(MOST_TABLE);
        c.smalls = c.chain(root.first, most);
        Some(c)
    }

    /// Which sector follows which: the table's own sectors are listed in the
    /// head, and past 109 of them in a chain of their own.
    fn table(&mut self, head: &[u8]) -> Option<Vec<u32>> {
        let mut places: Vec<u32> = numbers(&head[76..512]).filter(|&n| n < MARKS).collect();
        let mut more = u32_at(head, 68)?;
        let most = MOST_TABLE / self.sector as usize;
        while more < MARKS && places.len() < most {
            let sector = self.sector_at(more)?;
            let (list, last) = sector.split_at(sector.len() - 4);
            places.extend(numbers(list).filter(|&n| n < MARKS));
            let after = u32_at(last, 0)?;
            if after == more {
                break;
            }
            more = after;
        }
        let mut next = Vec::new();
        for place in places.into_iter().take(most) {
            let Some(sector) = self.sector_at(place) else {
                break;
            };
            next.extend(numbers(&sector));
        }
        Some(next)
    }

    /// One sector, short at the file's end.
    fn sector_at(&mut self, n: u32) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(self.sector as usize);
        let at = (u64::from(n) + 1) * self.sector;
        self.file.seek(SeekFrom::Start(at)).ok()?;
        (&mut self.file)
            .take(self.sector)
            .read_to_end(&mut out)
            .ok()?;
        (!out.is_empty()).then_some(out)
    }

    /// The sectors from `n` on, one after another, up to `most` bytes.
    fn chain(&mut self, mut n: u32, most: usize) -> Vec<u8> {
        let mut out = Vec::new();
        while n < MARKS && out.len() < most {
            let Some(sector) = self.sector_at(n) else {
                break;
            };
            out.extend(sector);
            n = self.next.get(n as usize).copied().unwrap_or(MARKS);
        }
        out.truncate(most);
        out
    }

    /// Its folders and streams, the root first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The first `most` bytes of the stream called `name`, wherever it lies.
    pub fn stream(&mut self, name: &str, most: usize) -> Option<Vec<u8>> {
        let entry = self.entries.iter().find(|e| !e.folder && e.name == name)?;
        let entry = entry.clone();
        Some(self.read(&entry, most))
    }

    pub fn read(&mut self, entry: &Entry, most: usize) -> Vec<u8> {
        let most = usize::try_from(entry.size).unwrap_or(most).min(most);
        if entry.size >= self.cutoff {
            return self.chain(entry.first, most);
        }
        let (mut n, mut out) = (entry.first, Vec::new());
        while n < MARKS && out.len() < most {
            let from = n as usize * self.small as usize;
            let Some(sector) = self.smalls.get(from..) else {
                break;
            };
            out.extend(&sector[..sector.len().min(self.small as usize)]);
            n = self.next_small.get(n as usize).copied().unwrap_or(MARKS);
        }
        out.truncate(most);
        out
    }
}

/// A directory's entry; None for a place no entry is in.
fn entry(b: &[u8]) -> Option<Entry> {
    let kind = b[66];
    if !matches!(kind, 1 | 2 | 5) {
        return None;
    }
    let units: Vec<u16> = b[..64]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| u16::from_le_bytes(*x))
        .take(usize::from(u16_at(b, 64)?) / 2)
        .take_while(|&u| u != 0)
        .collect();
    Some(Entry {
        name: String::from_utf16_lossy(&units),
        folder: kind == 1,
        size: u64::from(u32_at(b, 120)?),
        first: u32_at(b, 116)?,
    })
}

/// The value of property `id` in the first set of `\x05SummaryInformation`:
/// its type, and its bytes to the set's end.
pub fn property(set: &[u8], id: u32) -> Option<(u32, &[u8])> {
    if set.get(..2)? != [0xfe, 0xff] {
        return None;
    }
    let base = u32_at(set, 44)? as usize;
    let count = u32_at(set, base.checked_add(4)?)?.min(1000) as usize;
    (0..count).find_map(|n| {
        let at = base + 8 + n * 8;
        if u32_at(set, at)? != id {
            return None;
        }
        let value = base.checked_add(u32_at(set, at + 4)? as usize)?;
        Some((u32_at(set, value)?, set.get(value + 4..)?))
    })
}

/// The picture of itself a program keeps among a document's properties: a
/// metafile or a bitmap without its file's head, as the clipboard holds one.
#[derive(Debug)]
pub enum Kept<'a> {
    Metafile(&'a [u8]),
    Bitmap(&'a [u8]),
}

pub fn kept_picture(set: &[u8]) -> Option<Kept<'_>> {
    let (0x47, value) = property(set, 17)? else {
        return None;
    };
    let size = u32_at(value, 0)? as usize;
    let data = &value[4..value.len().min(size.checked_add(4)?)];
    if u32_at(data, 0)? != u32::MAX {
        return None;
    }
    let (kind, data) = (u32_at(data, 4)?, data.get(8..)?);
    match kind {
        // A metafile's size and handle come before it.
        3 => Some(Kept::Metafile(data.get(8..)?)),
        14 => Some(Kept::Metafile(data)),
        8 => Some(Kept::Bitmap(data)),
        _ => None,
    }
}

#[cfg(test)]
mod made;

#[cfg(test)]
mod tests {
    use super::made::{compound, summary};
    use super::*;
    use std::io::Cursor;

    #[test]
    fn short_and_long_streams_are_read_back() {
        let long: Vec<u8> = (0..100_000u32).map(|n| (n % 251) as u8).collect();
        let b = compound(&[("short", b"a few words"), ("long", &long), ("empty", b"")]);
        let mut c = Compound::open(Cursor::new(&b)).unwrap();
        assert_eq!(c.stream("short", 100).unwrap(), b"a few words");
        assert_eq!(c.stream("short", 5).unwrap(), b"a few");
        assert_eq!(c.stream("long", 1 << 20).unwrap(), long);
        assert_eq!(c.stream("empty", 10).unwrap(), b"");
        assert_eq!(c.stream("none", 10), None);
        let names: Vec<&str> = c.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Root Entry", "short", "long", "empty"]);
    }

    #[test]
    fn a_broken_one_ends_where_it_breaks() {
        let long = vec![7u8; 60_000];
        let whole = compound(&[("long", &long), ("short", b"words")]);
        for cut in (0..whole.len()).step_by(501) {
            if let Some(mut c) = Compound::open(Cursor::new(&whole[..cut])) {
                c.stream("long", 1 << 20);
            }
        }
        // Every sector of the table made to point at the first: a loop.
        let mut b = whole.clone();
        let table = b.len() - 512 * whole[44] as usize;
        for x in b[table..].as_chunks_mut::<4>().0 {
            *x = [0; 4];
        }
        if let Some(mut c) = Compound::open(Cursor::new(&b)) {
            assert!(c.stream("long", 1 << 20).is_none_or(|s| s.len() <= 1 << 20));
        }
        assert!(Compound::open(Cursor::new(b"\xd0\xcf\x11\xe0")).is_none());
    }

    #[test]
    fn a_picture_among_the_properties_is_found() {
        let value = |kind: u32, data: &[u8]| {
            let mut v = (8 + data.len() as u32).to_le_bytes().to_vec();
            v.extend(u32::MAX.to_le_bytes());
            v.extend(kind.to_le_bytes());
            v.extend(data);
            v
        };
        let emf = summary(17, 0x47, &value(14, b"records"));
        assert!(matches!(
            kept_picture(&emf),
            Some(Kept::Metafile(b"records"))
        ));
        let wmf = summary(17, 0x47, &value(3, b"8 bytes.records"));
        assert!(matches!(
            kept_picture(&wmf),
            Some(Kept::Metafile(b"records"))
        ));
        let dib = summary(17, 0x47, &value(8, b"rows"));
        assert!(matches!(kept_picture(&dib), Some(Kept::Bitmap(b"rows"))));
        assert!(kept_picture(&summary(2, 30, b"title")).is_none());
        assert_eq!(
            property(&summary(18, 30, b"\x05\0\0\0Visio"), 18)
                .unwrap()
                .0,
            30
        );
    }
}
