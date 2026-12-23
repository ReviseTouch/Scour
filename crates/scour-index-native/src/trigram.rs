//! Narrowing the walk to the blocks that could match.
//!
//! A posting list holds *block numbers*, not rows: which groups of [`BLOCK`]
//! rows hold a trigram. A name containing the needle holds every trigram of it,
//! so no match is missed; a surviving block without one costs microseconds.

use crate::columns::BLOCK;
use crate::names::Folded;
use crate::varint;

/// A trigram is three consecutive bytes of the folded name. Bytes, not
/// characters: query and name are folded by the same code, so a window landing
/// inside a multi-byte character is the same non-character on both sides.
pub fn for_each(folded: &[u8], mut f: impl FnMut(u32)) {
    for w in folded.windows(3) {
        f((u32::from(w[0]) << 16) | (u32::from(w[1]) << 8) | u32::from(w[2]));
    }
}

/// Above this share of blocks a trigram is not stored: it would narrow to most
/// of the index while costing the largest posting list in the file.
const TOO_COMMON: f64 = 0.4;

/// What the dictionary records for a trigram that is present everywhere.
const UNINDEXED: u32 = u32::MAX;

#[derive(Debug, Default)]
struct List {
    /// Last block appended, so the next one can be stored as a difference.
    last: u32,
    count: u32,
    bytes: Vec<u8>,
}

/// Every trigram's list, found by its first two bytes and then its third: two
/// reads where a hash table cost a hash and a probe for every block it is in.
#[derive(Debug)]
struct Lists {
    /// One more than the page of each first two bytes, or 0.
    pages_at: Vec<u32>,
    /// One more than the place in `lists` of each third byte, or 0.
    pages: Vec<[u32; 256]>,
    lists: Vec<List>,
}

impl Lists {
    fn of(&mut self, key: u32) -> &mut List {
        let page = &mut self.pages_at[(key >> 8) as usize];
        if *page == 0 {
            self.pages.push([0; 256]);
            *page = self.pages.len() as u32;
        }
        let list = &mut self.pages[*page as usize - 1][(key & 0xff) as usize];
        if *list == 0 {
            self.lists.push(List::default());
            *list = self.lists.len() as u32;
        }
        &mut self.lists[*list as usize - 1]
    }

    /// Every trigram met and its list, in the order of the trigrams.
    fn in_order(&self) -> impl Iterator<Item = (u32, &List)> {
        let pages = self
            .pages_at
            .iter()
            .enumerate()
            .filter(|(_, page)| **page != 0);
        pages.flat_map(move |(first, &page)| {
            let lists = self.pages[page as usize - 1].iter().enumerate();
            lists
                .filter(|(_, list)| **list != 0)
                .map(move |(last, &list)| {
                    let key = (first as u32) << 8 | last as u32;
                    (key, &self.lists[list as usize - 1])
                })
        })
    }
}

/// Collects, one block at a time. Lists are delta-encoded as they are appended
/// — blocks arrive in increasing order — so nothing is buffered or sorted.
#[derive(Debug)]
pub struct TrigramWriter {
    lists: Lists,
    /// Trigrams seen in the block being filled: a bitmap over the whole 24-bit
    /// key space — 2 MB, one segment — plus the keys set, so clearing costs
    /// what was set rather than the key space.
    seen_bits: Vec<u64>,
    seen_list: Vec<u32>,
    /// The writer folds rather than trusting the caller: a name indexed under
    /// its own spelling and searched folded is a *false negative*.
    fold: Folded,
    block: u32,
    rows: usize,
}

impl Default for TrigramWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl TrigramWriter {
    pub fn new() -> TrigramWriter {
        TrigramWriter {
            lists: Lists {
                pages_at: vec![0; 1 << 16],
                pages: Vec::new(),
                lists: Vec::new(),
            },
            // 2^24 bits, one per possible key.
            seen_bits: vec![0u64; (1 << 24) / 64],
            seen_list: Vec::new(),
            fold: Folded::default(),
            block: 0,
            rows: 0,
        }
    }

    /// Add one row's name, as the filesystem spells it.
    pub fn push(&mut self, name: &[u8]) {
        record_keys(
            self.fold.fold_bytes(name),
            &mut self.seen_bits,
            &mut self.seen_list,
        );
        self.finish_row();
    }

    /// The segment builder already folded this name into its name arena.
    /// Public callers still use `push`, which folds its input itself.
    pub(crate) fn push_folded(&mut self, name: &[u8]) {
        record_keys(name, &mut self.seen_bits, &mut self.seen_list);
        self.finish_row();
    }

    fn finish_row(&mut self) {
        self.rows += 1;
        if self.rows.is_multiple_of(BLOCK) {
            self.seal();
        }
    }

    fn seal(&mut self) {
        for key in self.seen_list.drain(..) {
            self.seen_bits[(key >> 6) as usize] &= !(1u64 << (key & 63));
            let list = self.lists.of(key);
            // The difference from the previous block, which for the first is
            // the block number itself.
            varint::put(&mut list.bytes, u64::from(self.block - list.last));
            list.last = self.block;
            list.count += 1;
        }
        self.block += 1;
    }

    /// Dictionary and postings.
    pub fn finish(mut self) -> (Vec<u8>, Vec<u8>) {
        if !self.seen_list.is_empty() {
            self.seal();
        }
        let blocks = self.block;
        let cutoff = (f64::from(blocks) * TOO_COMMON) as u32;

        let len = self.lists.lists.len();
        let mut post = Vec::new();
        let mut dict = Vec::with_capacity(8 + len * 8);
        dict.extend_from_slice(&(len as u32).to_le_bytes());
        dict.extend_from_slice(&blocks.to_le_bytes());
        for (key, list) in self.lists.in_order() {
            dict.extend_from_slice(&key.to_le_bytes());
            if list.count > cutoff {
                dict.extend_from_slice(&UNINDEXED.to_le_bytes());
                continue;
            }
            dict.extend_from_slice(&(post.len() as u32).to_le_bytes());
            varint::put(&mut post, u64::from(list.count));
            post.extend_from_slice(&list.bytes);
        }
        (dict, post)
    }
}

fn record_keys(folded: &[u8], bits: &mut [u64], list: &mut Vec<u32>) {
    for_each(folded, |key| {
        let (word, bit) = ((key >> 6) as usize, 1u64 << (key & 63));
        if bits[word] & bit == 0 {
            bits[word] |= bit;
            list.push(key);
        }
    });
}

/// What the dictionary says about one trigram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lookup<'a> {
    /// No row in this segment contains it. An answer, not a failure.
    Absent,
    /// Present in too many blocks to be worth storing. Narrows nothing.
    Everywhere,
    /// A delta-encoded list of block numbers.
    Blocks { count: u32, bytes: &'a [u8] },
}

/// The index, read in place.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrigramIndex<'a> {
    entries: &'a [u8],
    post: &'a [u8],
    len: usize,
    blocks: u32,
}

impl<'a> TrigramIndex<'a> {
    pub fn open(dict: &'a [u8], post: &'a [u8]) -> Option<TrigramIndex<'a>> {
        if dict.len() < 8 {
            return None;
        }
        let len = u32::from_le_bytes(dict[0..4].try_into().ok()?) as usize;
        let blocks = u32::from_le_bytes(dict[4..8].try_into().ok()?);
        let entries = dict.get(8..8 + len * 8)?;
        Some(TrigramIndex {
            entries,
            post,
            len,
            blocks,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn blocks(&self) -> u32 {
        self.blocks
    }

    fn key_at(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.entries[i * 8..i * 8 + 4].try_into().expect("4 bytes"))
    }

    fn off_at(&self, i: usize) -> u32 {
        u32::from_le_bytes(
            self.entries[i * 8 + 4..i * 8 + 8]
                .try_into()
                .expect("4 bytes"),
        )
    }

    fn lookup(&self, key: u32) -> Lookup<'a> {
        let mut lo = 0usize;
        let mut hi = self.len;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.key_at(mid).cmp(&key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let off = self.off_at(mid);
                    if off == UNINDEXED {
                        return Lookup::Everywhere;
                    }
                    let Some(rest) = self.post.get(off as usize..) else {
                        return Lookup::Everywhere;
                    };
                    let Some((count, used)) = varint::get(rest) else {
                        return Lookup::Everywhere;
                    };
                    return Lookup::Blocks {
                        count: count as u32,
                        bytes: &rest[used..],
                    };
                }
            }
        }
        Lookup::Absent
    }

    /// The blocks of a list, ascending; `None` for one that is damaged, which
    /// narrows nothing.
    fn decode(&self, count: u32, bytes: &[u8]) -> Option<Vec<u32>> {
        // Every entry is at least a byte: a count the list cannot hold is not
        // allowed to size anything.
        let mut out = Vec::with_capacity((count as usize).min(bytes.len()));
        let mut at = 0usize;
        let mut block = 0u64;
        for nth in 0..count {
            let (delta, used) = varint::get(bytes.get(at..)?)?;
            block = block.checked_add(delta)?;
            if nth > 0 && delta == 0 || block >= u64::from(self.blocks) {
                return None;
            }
            out.push(block as u32);
            at += used;
        }
        Some(out)
    }

    /// Blocks that could contain `folded`. `None` means walk everything — a
    /// slower answer, never a wrong one, and what a term under three bytes
    /// gets. `Some(empty)` means the segment holds nothing that matches.
    pub fn candidates(&self, folded: &[u8]) -> Option<Vec<u32>> {
        if self.len == 0 || folded.len() < 3 {
            return None;
        }
        let mut keys: Vec<u32> = Vec::new();
        for_each(folded, |k| keys.push(k));
        keys.sort_unstable();
        keys.dedup();

        let mut lists: Vec<(u32, &[u8])> = Vec::with_capacity(keys.len());
        for k in keys {
            match self.lookup(k) {
                // One trigram nobody has is the whole answer.
                Lookup::Absent => return Some(Vec::new()),
                Lookup::Everywhere => {}
                Lookup::Blocks { count, bytes } => lists.push((count, bytes)),
            }
        }
        // Cheapest first: the intersection only shrinks, so every later pass
        // is over the smallest set so far.
        lists.sort_unstable_by_key(|(count, _)| *count);
        let mut lists = lists
            .into_iter()
            .filter_map(|(count, bytes)| self.decode(count, bytes));
        let mut out = lists.next()?;
        while !out.is_empty()
            && let Some(other) = lists.next()
        {
            out = intersect(&out, &other);
        }
        // Narrowing to most of the index is not narrowing. The walk would visit
        // nearly everything anyway and would have paid for this as well.
        if out.len() as u32 * 2 > self.blocks {
            return None;
        }
        Some(out)
    }

    /// Blocks that could hold `folded` with some of its trigrams spoiled: a
    /// name near the term still holds all but `spoiled` of the term's windows,
    /// so a block holding fewer than that is not read. `None` means walk
    /// everything, which is all a short term or a generous allowance can say.
    pub fn candidates_near(&self, folded: &[u8], spoiled: usize) -> Option<Vec<u32>> {
        let windows = folded.len().saturating_sub(2);
        if self.len == 0 || windows <= spoiled {
            return None;
        }
        let mut need = windows - spoiled;
        let mut keys: Vec<u32> = Vec::with_capacity(windows);
        for_each(folded, |k| keys.push(k));
        keys.sort_unstable();
        // How many of the term's windows each block holds, a repeat counted
        // as often as the term repeats it.
        let mut held = vec![0u8; self.blocks as usize];
        for same in keys.chunk_by(|a, b| a == b) {
            let weight = same.len();
            let blocks = match self.lookup(same[0]) {
                Lookup::Absent => continue,
                Lookup::Everywhere => None,
                Lookup::Blocks { count, bytes } => self.decode(count, bytes),
            };
            let Some(blocks) = blocks else {
                // Held by every block, as far as anyone can say.
                need = need.saturating_sub(weight);
                continue;
            };
            for block in blocks {
                if let Some(n) = held.get_mut(block as usize) {
                    *n = n.saturating_add(weight as u8);
                }
            }
        }
        if need == 0 {
            return None;
        }
        let out: Vec<u32> = (0..self.blocks)
            .filter(|&b| usize::from(held[b as usize]) >= need)
            .collect();
        if out.len() as u32 * 2 > self.blocks {
            return None;
        }
        Some(out)
    }
}

/// Both sorted; one pass.
fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len().min(b.len()));
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build an index over names, one block per `BLOCK` of them.
    fn build(names: &[&str]) -> (Vec<u8>, Vec<u8>) {
        let mut w = TrigramWriter::new();
        for n in names {
            w.push(n.as_bytes());
        }
        w.finish()
    }

    #[test]
    fn every_matching_block_survives_the_intersection() {
        // A false positive costs microseconds; a false negative is a file the
        // user cannot find.
        let names: Vec<String> = (0..2_000)
            .map(|i| match i % 7 {
                0 => format!("rapor-{i}.pdf"),
                1 => format!("main_{i}.rs"),
                2 => format!("Colpan{i}.toml"),
                _ => format!("file{i}.txt"),
            })
            .collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (dict, post) = build(&refs);
        let idx = TrigramIndex::open(&dict, &post).expect("open");

        for needle in ["rapor", "main", "colpan", "file", "pdf", "por-", "n_1"] {
            let want: Vec<u32> = refs
                .iter()
                .enumerate()
                .filter(|(_, n)| n.to_lowercase().contains(needle))
                .map(|(i, _)| (i / BLOCK) as u32)
                .collect();
            match idx.candidates(needle.as_bytes()) {
                // Walking everything is always allowed.
                None => {}
                Some(got) => {
                    for b in want {
                        assert!(got.contains(&b), "{needle:?} lost block {b} of {got:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_trigram_nobody_has_is_an_answer_on_its_own() {
        let (dict, post) = build(&["main.rs", "lib.rs", "rapor.pdf"]);
        let idx = TrigramIndex::open(&dict, &post).expect("open");
        assert_eq!(idx.candidates(b"zzzz"), Some(Vec::new()));
        assert_eq!(idx.candidates(b"qqq"), Some(Vec::new()));
    }

    #[test]
    fn a_term_too_short_to_have_a_trigram_asks_for_the_whole_walk() {
        let (dict, post) = build(&["main.rs", "lib.rs"]);
        let idx = TrigramIndex::open(&dict, &post).expect("open");
        assert_eq!(idx.candidates(b"ab"), None);
        assert_eq!(idx.candidates(b"a"), None);
        assert_eq!(idx.candidates(b""), None);
    }

    #[test]
    fn a_selective_term_narrows_to_almost_nothing() {
        // The reason this file exists.
        let mut names: Vec<String> = (0..12_800).map(|i| format!("file{i}.txt")).collect();
        names[5_000] = "the-only-rapor.pdf".into();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (dict, post) = build(&refs);
        let idx = TrigramIndex::open(&dict, &post).expect("open");
        let got = idx.candidates(b"rapor").expect("narrowed");
        assert_eq!(got, vec![(5_000 / BLOCK) as u32]);
    }

    #[test]
    fn a_trigram_in_every_block_is_recorded_as_present_rather_than_stored() {
        // `.tx` is in every one of these, so storing its list would cost the
        // largest posting in the file to narrow nothing.
        let names: Vec<String> = (0..12_800).map(|i| format!("file{i}.txt")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (dict, post) = build(&refs);
        let idx = TrigramIndex::open(&dict, &post).expect("open");
        assert_eq!(idx.lookup(0x2e_74_78), Lookup::Everywhere, ".tx");
        // And a query made only of such trigrams asks for the full walk rather
        // than claiming there is nothing.
        assert_eq!(idx.candidates(b".txt"), None);
    }

    #[test]
    fn an_empty_index_is_readable_and_narrows_nothing() {
        let (dict, post) = build(&[]);
        let idx = TrigramIndex::open(&dict, &post).expect("open");
        assert!(idx.is_empty());
        assert_eq!(idx.candidates(b"rapor"), None);
        assert!(TrigramIndex::open(&[], &[]).is_none());
    }

    /// Whatever a damaged list says, the blocks come in order, each once and none
    /// past the last: what searches them counts on it.
    #[test]
    fn a_damaged_list_gives_blocks_in_order_or_none() {
        let names: Vec<String> = (0..4_000)
            .map(|i| format!("{}{i}.txt", ["rapor", "file", "x"][i / 40 % 3]))
            .collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (dict, post) = build(&refs);
        let mut unread = 0;
        for at in 0..post.len() {
            for byte in [0, 1, 0x7f, 0x80, 0xff] {
                let mut bad = post.clone();
                bad[at] = byte;
                let idx = TrigramIndex::open(&dict, &bad).expect("open");
                for blocks in [
                    idx.candidates(b"rapor"),
                    idx.candidates(b"rapor12"),
                    idx.candidates_near(b"rapor12", 2),
                ] {
                    let Some(blocks) = blocks else {
                        unread += 1;
                        continue;
                    };
                    assert!(blocks.is_sorted_by(|a, b| a < b), "{at}: {blocks:?}");
                    assert!(blocks.last().is_none_or(|&b| b < idx.blocks()));
                }
            }
        }
        assert!(unread > 0);
    }

    #[test]
    fn two_builds_of_the_same_input_agree_byte_for_byte() {
        let names: Vec<String> = (0..300).map(|i| format!("f{i}.rs")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(build(&refs), build(&refs));
    }
}
