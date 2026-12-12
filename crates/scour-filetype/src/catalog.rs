//! Lazy `OnceLock` decoder for the embedded `catalog.deflate` binary table.

use std::io::Read;
use std::sync::OnceLock;

use flate2::read::DeflateDecoder;

use crate::types::Container;

const EMBEDDED: &[u8] = include_bytes!("catalog.deflate");

#[derive(Clone, Copy)]
pub(crate) struct RawFormat {
    pub ext: u32,
    pub name_en: u32,
    pub name_tr: u32,
    pub full_name: u32,
    pub desc_en: u32,
    pub desc_tr: u32,
    pub developer: u32,
    pub mime: u32,
    pub container: Container,
}

pub(crate) struct Clause {
    pub offset: u16,
    pub range: u16,
    pub pat: Vec<u8>,
    pub mask: Option<Vec<u8>>,
}

pub(crate) struct MagicRule {
    pub format_idx: u16,
    pub clauses: Vec<Clause>,
}

pub(crate) struct Catalog {
    pool: Vec<u8>,
    strings: Vec<(u32, u16)>,
    pub formats: Vec<RawFormat>,
    exts: Vec<(u32, u16)>,
    names: Vec<(u32, u16)>,
    magics: Vec<MagicRule>,
}

pub(crate) fn get() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog::decode(EMBEDDED).expect("valid embedded catalog.deflate"))
}

impl Catalog {
    pub fn str_at(&self, idx: u32) -> &str {
        let Some(&(off, len)) = self.strings.get(idx as usize) else {
            return "";
        };
        let start = off as usize;
        let end = start + usize::from(len);
        std::str::from_utf8(&self.pool[start..end]).unwrap_or("")
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        (self.formats.len(), self.exts.len(), self.magics.len())
    }

    pub fn find_ext(&self, lower_ext: &str) -> Option<usize> {
        let idx = self
            .exts
            .binary_search_by(|&(sid, _)| self.str_at(sid).cmp(lower_ext))
            .ok()?;
        Some(usize::from(self.exts[idx].1))
    }

    pub fn find_name(&self, lower_name: &str) -> Option<usize> {
        let idx = self
            .names
            .binary_search_by(|&(sid, _)| self.str_at(sid).cmp(lower_name))
            .ok()?;
        Some(usize::from(self.names[idx].1))
    }

    pub fn find_magic(&self, head: &[u8]) -> Option<usize> {
        if head.len() < 2 {
            return None;
        }
        self.magics
            .iter()
            .find(|rule| rule.clauses.iter().all(|c| matches_clause(head, c)))
            .map(|r| usize::from(r.format_idx))
    }

    fn decode(compressed: &[u8]) -> Option<Self> {
        let mut raw = Vec::with_capacity(compressed.len() * 3);
        DeflateDecoder::new(compressed).read_to_end(&mut raw).ok()?;
        let mut cur = Cursor(&raw);
        if cur.bytes(4)? != b"SFT1" {
            return None;
        }
        let pool_len = cur.u32()? as usize;
        let pool = cur.bytes(pool_len)?.to_vec();
        let str_count = cur.u32()? as usize;
        let mut strings = Vec::with_capacity(str_count);
        for _ in 0..str_count {
            strings.push((cur.u32()?, cur.u16()?));
        }
        let fmt_count = cur.u32()? as usize;
        let mut formats = Vec::with_capacity(fmt_count);
        for _ in 0..fmt_count {
            formats.push(RawFormat {
                ext: cur.u32()?,
                name_en: cur.u32()?,
                name_tr: cur.u32()?,
                full_name: cur.u32()?,
                desc_en: cur.u32()?,
                desc_tr: cur.u32()?,
                developer: cur.u32()?,
                mime: cur.u32()?,
                container: Container::from_u8(cur.u8()?),
            });
        }
        let ext_count = cur.u32()? as usize;
        let mut exts = Vec::with_capacity(ext_count);
        for _ in 0..ext_count {
            exts.push((cur.u32()?, cur.u16()?));
        }
        let name_count = cur.u32()? as usize;
        let mut names = Vec::with_capacity(name_count);
        for _ in 0..name_count {
            names.push((cur.u32()?, cur.u16()?));
        }
        let mag_count = cur.u32()? as usize;
        let mut magics = Vec::with_capacity(mag_count);
        for _ in 0..mag_count {
            let format_idx = cur.u16()?;
            let _prio = cur.u8()?;
            let ccount = cur.u8()? as usize;
            let mut clauses = Vec::with_capacity(ccount);
            for _ in 0..ccount {
                let offset = cur.u16()?;
                let range = cur.u16()?;
                let plen = cur.u8()? as usize;
                let pat = cur.bytes(plen)?.to_vec();
                let mask = if cur.u8()? != 0 {
                    Some(cur.bytes(plen)?.to_vec())
                } else {
                    None
                };
                clauses.push(Clause {
                    offset,
                    range,
                    pat,
                    mask,
                });
            }
            magics.push(MagicRule {
                format_idx,
                clauses,
            });
        }
        Some(Self {
            pool,
            strings,
            formats,
            exts,
            names,
            magics,
        })
    }
}

fn matches_clause(head: &[u8], c: &Clause) -> bool {
    let start = usize::from(c.offset);
    let max_extra = usize::from(c.range);
    let plen = c.pat.len();
    if plen == 0 || head.len() < start + plen {
        return false;
    }
    let last_pos = (start + max_extra).min(head.len() - plen);
    (start..=last_pos).any(|pos| {
        let slice = &head[pos..pos + plen];
        match &c.mask {
            None => slice == c.pat.as_slice(),
            Some(m) => slice
                .iter()
                .zip(&c.pat)
                .zip(m)
                .all(|((&b, &p), &mk)| (b & mk) == (p & mk)),
        }
    })
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }
}
