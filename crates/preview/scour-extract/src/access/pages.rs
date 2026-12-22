//! The pages an Access database is made of: read one at a time, unlocked
//! where the file only hides them, and the rows and maps found on them.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};

/// Pages read in all, and pages one table's map gives.
const MOST_PAGES: usize = 8_192;
const MOST_MAPPED: usize = 2_048;

pub(super) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(super) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The cipher the format hides its header with, and an encoded file's pages.
pub(super) fn rc4(key: [u8; 4], b: &mut [u8]) {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % 4]);
        s.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0u8, 0u8);
    for x in b {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[usize::from(i)]);
        s.swap(usize::from(i), usize::from(j));
        *x ^= s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))];
    }
}

/// The key every file's header is hidden with.
pub(super) const HEADER: [u8; 4] = [0xc7, 0xda, 0x39, 0x6b];

pub(super) struct Pages {
    file: File,
    size: usize,
    /// Access 2000 and after: wider pages, and text of two bytes a letter.
    pub new: bool,
    /// What its pages are encoded with; 0 where they are not.
    key: u32,
    cache: HashMap<u32, Vec<u8>>,
}

impl Pages {
    pub fn open(mut file: File) -> Result<Pages, String> {
        let mut head = [0u8; 0x98];
        file.read_exact(&mut head).map_err(|e| e.to_string())?;
        if !head[4..].starts_with(b"Standard Jet DB\0")
            && !head[4..].starts_with(b"Standard ACE DB\0")
        {
            return Err("not an Access database".into());
        }
        let new = head[0x14] != 0;
        rc4(HEADER, &mut head[0x18..][..if new { 128 } else { 126 }]);
        Ok(Pages {
            file,
            size: if new { 4096 } else { 2048 },
            new,
            key: u32_at(&head, 0x3e).unwrap_or(0),
            cache: HashMap::new(),
        })
    }

    /// Whether as many pages were read as one preview may.
    pub fn spent(&self) -> bool {
        self.cache.len() >= MOST_PAGES
    }

    pub fn page(&mut self, n: u32) -> Option<&[u8]> {
        if !self.cache.contains_key(&n) {
            if n == 0 || self.spent() {
                return None;
            }
            let mut b = vec![0u8; self.size];
            let at = u64::from(n) * self.size as u64;
            self.file.seek(SeekFrom::Start(at)).ok()?;
            self.file.read_exact(&mut b).ok()?;
            if self.key != 0 {
                rc4((self.key ^ n).to_le_bytes(), &mut b);
            }
            self.cache.insert(n, b);
        }
        self.cache.get(&n).map(Vec::as_slice)
    }

    /// A table's definition whole: a page, and those it says come after.
    pub fn definition(&mut self, page: u32) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut next = page;
        for turn in 0..32 {
            let b = self.page(next)?;
            if b[0] != 2 {
                return None;
            }
            next = u32_at(b, 4)?;
            out.extend(&b[if turn == 0 { 0 } else { 8 }..]);
            if next == 0 {
                break;
            }
        }
        Some(out)
    }

    /// Where each row on a page of data starts and ends; a deleted one left.
    pub fn rows_on(&mut self, page: u32) -> Option<Vec<(usize, usize, bool)>> {
        let (size, at) = (self.size, if self.new { 12 } else { 8 });
        let b = self.page(page)?;
        if b[0] != 1 {
            return None;
        }
        let count = usize::from(u16_at(b, at)?).min(size / 2);
        let mut end = size;
        let mut out = Vec::with_capacity(count);
        for n in 0..count {
            let entry = u16_at(b, at + 2 + n * 2)?;
            let start = usize::from(entry & 0x1fff);
            if start > end {
                break;
            }
            // 0x8000 is a deleted row, 0x4000 one moved to another page.
            if entry & 0x8000 == 0 {
                out.push((start, end, entry & 0x4000 != 0));
            }
            end = start;
        }
        Some(out)
    }

    /// A row's bytes, followed to where it was moved.
    pub fn row(&mut self, page: u32, (start, end, moved): (usize, usize, bool)) -> Option<Vec<u8>> {
        let b = self.page(page)?.get(start..end)?;
        if moved {
            let to = u32_at(b, 0)?;
            return self.pointed(to);
        }
        Some(b.to_vec())
    }

    /// The bytes a pointer gives: a row's number in its low byte, its page
    /// above that.
    pub fn pointed(&mut self, to: u32) -> Option<Vec<u8>> {
        let (row, page) = (to as usize & 0xff, to >> 8);
        let (size, at) = (self.size, if self.new { 14 } else { 10 });
        let b = self.page(page)?;
        let start = usize::from(u16_at(b, at + row * 2)? & 0x1fff);
        let end = match row {
            0 => size,
            _ => usize::from(u16_at(b, at + row * 2 - 2)? & 0x1fff),
        };
        Some(b.get(start..end)?.to_vec())
    }

    /// The pages a map marks: its bits from a page of its own on, or, for a
    /// large table, bits on pages the map points at.
    pub fn mapped(&mut self, map: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let Some(b) = self.pointed(map) else {
            return out;
        };
        match b.first() {
            Some(0) => marked(&b[5.min(b.len())..], u32_at(&b, 1).unwrap_or(0), &mut out),
            Some(1) => {
                let each = (self.size as u32 - 4) * 8;
                for (n, to) in b[1..].as_chunks::<4>().0.iter().enumerate() {
                    let to = u32::from_le_bytes(*to);
                    if to != 0
                        && out.len() < MOST_MAPPED
                        && let Some(bits) = self.page(to)
                    {
                        marked(&bits[4..], (n as u32).saturating_mul(each), &mut out);
                    }
                }
            }
            _ => {}
        }
        out
    }
}

fn marked(bits: &[u8], first: u32, out: &mut Vec<u32>) {
    for (n, byte) in bits.iter().enumerate() {
        for bit in 0..8 {
            if byte >> bit & 1 == 1 && out.len() < MOST_MAPPED {
                out.push(first.saturating_add(n as u32 * 8 + bit));
            }
        }
    }
}
