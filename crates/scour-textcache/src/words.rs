//! Which kept texts hold a word, known without opening one: every word of
//! every text, folded, in one dictionary, and for each word the texts it is
//! in. A piece of a word is looked for in the dictionary itself — Turkish
//! puts a word's endings on it, and `sözleşme` stands in 70 words of this
//! machine's texts — so a text none of whose words holds the piece cannot
//! hold it. Folded past any matcher's reading (case, every mark), a text
//! said to lack a piece lacks it however the search compares letters.

use std::collections::HashMap;

use hashbrown::HashTable;
use icu_normalizer::DecomposingNormalizerBorrowed;

use crate::table::hash;

/// A text by its place: its block, then its offset in it.
pub(crate) fn place(block: u32, offset: u32) -> u64 {
    (u64::from(block) << 32) | u64::from(offset)
}

#[derive(Default)]
pub(crate) struct Words {
    /// The words end to end, each followed by a line break.
    dict: String,
    starts: Vec<u32>,
    table: HashTable<u32>,
    /// Each word's texts by id, rising, as LEB128 deltas.
    lists: Vec<Vec<u8>>,
    last: Vec<u32>,
    ids: HashMap<u64, u32>,
    next: u32,
    fold: Fold,
    word: String,
    /// The last answer of [`Words::holding`], asked again by every group of
    /// one search: the alternatives, the texts there were, the answer.
    held: Option<(Vec<String>, u32, std::sync::Arc<[u64]>)>,
}

/// The index's size and what it took, for a measurement.
#[derive(Debug, Clone, Copy, Default)]
pub struct WordsStats {
    pub words: u64,
    pub texts: u64,
    /// Dictionary, lists and tables, about.
    pub memory: u64,
}

impl Words {
    /// Adds the text at `place`; a place seen before is left.
    pub(crate) fn add(&mut self, place: u64, text: &str) {
        if self.ids.contains_key(&place) {
            return;
        }
        let id = self.next;
        self.next += 1;
        self.ids.insert(place, id);
        let mut word = std::mem::take(&mut self.word);
        let mut fold = std::mem::take(&mut self.fold);
        fold.each_word(text, &mut word, |w| self.note(w, id));
        self.word = word;
        self.fold = fold;
    }

    fn note(&mut self, word: &str, id: u32) {
        let h = hash(word.as_bytes());
        let (dict, starts) = (&self.dict, &self.starts);
        let found = self
            .table
            .find(h, |&w| word_at(dict, starts, w) == word)
            .copied();
        let w = match found {
            Some(w) => w as usize,
            None => {
                let w = self.starts.len() as u32;
                self.starts.push(self.dict.len() as u32);
                self.dict.push_str(word);
                self.dict.push('\n');
                self.lists.push(Vec::new());
                self.last.push(u32::MAX);
                let (dict, starts) = (&self.dict, &self.starts);
                self.table
                    .insert_unique(h, w, |&w| hash(word_at(dict, starts, w).as_bytes()));
                w as usize
            }
        };
        let last = self.last[w];
        if last == id {
            return;
        }
        let delta = if last == u32::MAX { id } else { id - last };
        leb128(&mut self.lists[w], delta);
        self.last[w] = id;
    }

    /// The text once at `from` is at `to` now.
    pub(crate) fn moved(&mut self, from: u64, to: u64) {
        if let Some(id) = self.ids.remove(&from) {
            self.ids.insert(to, id);
        }
    }

    pub(crate) fn forget(&mut self, place: u64) {
        self.ids.remove(&place);
    }

    pub(crate) fn knows(&self, place: u64) -> bool {
        self.ids.contains_key(&place)
    }

    /// The texts that may hold any of `alternatives`, by id; None when one of
    /// them has no letter or digit to look for.
    pub(crate) fn holding(&mut self, alternatives: &[String]) -> Option<std::sync::Arc<[u64]>> {
        if let Some((asked, next, answer)) = &self.held
            && asked == alternatives
            && *next == self.next
        {
            return Some(answer.clone());
        }
        let mut any = vec![0u64; (self.next as usize).div_ceil(64)];
        for alternative in alternatives {
            let mut pieces = Vec::new();
            let mut word = String::new();
            self.fold
                .each_word(alternative, &mut word, |w| pieces.push(w.to_owned()));
            if pieces.is_empty() {
                return None;
            }
            let mut all: Option<Vec<u64>> = None;
            for piece in &pieces {
                let these = self.with_piece(piece);
                all = Some(match all {
                    None => these,
                    Some(mut all) => {
                        all.iter_mut().zip(&these).for_each(|(a, b)| *a &= b);
                        all
                    }
                });
            }
            for (a, b) in any.iter_mut().zip(all.unwrap_or_default()) {
                *a |= b;
            }
        }
        let any: std::sync::Arc<[u64]> = any.into();
        self.held = Some((alternatives.to_vec(), self.next, any.clone()));
        Some(any)
    }

    /// The texts of every word `piece` is in.
    fn with_piece(&self, piece: &str) -> Vec<u64> {
        let mut set = vec![0u64; (self.next as usize).div_ceil(64)];
        let mut last_word = usize::MAX;
        for at in memchr::memmem::find_iter(self.dict.as_bytes(), piece.as_bytes()) {
            let w = self.starts.partition_point(|&s| s as usize <= at) - 1;
            if w == last_word {
                continue;
            }
            last_word = w;
            let mut id = 0u32;
            let mut first = true;
            let mut list = self.lists[w].as_slice();
            while let Some(delta) = read_leb128(&mut list) {
                id = if first { delta } else { id + delta };
                first = false;
                set[id as usize / 64] |= 1 << (id % 64);
            }
        }
        set
    }

    /// Whether the text at `place` is outside `holding`; None when it was
    /// never added.
    pub(crate) fn lacks(&self, place: u64, holding: &[u64]) -> Option<bool> {
        let id = *self.ids.get(&place)? as usize;
        Some(
            holding
                .get(id / 64)
                .is_none_or(|w| w & (1 << (id % 64)) == 0),
        )
    }

    pub(crate) fn stats(&self) -> WordsStats {
        let lists: usize = self.lists.iter().map(|l| l.capacity() + 24).sum();
        WordsStats {
            words: self.starts.len() as u64,
            texts: self.ids.len() as u64,
            memory: (self.dict.capacity()
                + self.starts.capacity() * 4
                + self.table.capacity() * 5
                + lists
                + self.last.capacity() * 4
                + self.ids.capacity() * 13) as u64,
        }
    }
}

fn word_at<'a>(dict: &'a str, starts: &[u32], w: u32) -> &'a str {
    let from = starts[w as usize] as usize;
    let len = dict.as_bytes()[from..]
        .iter()
        .position(|&b| b == b'\n')
        .unwrap_or(0);
    &dict[from..from + len]
}

fn leb128(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_leb128(b: &mut &[u8]) -> Option<u32> {
    let mut v = 0u32;
    let mut shift = 0;
    loop {
        let (&x, rest) = b.split_first()?;
        *b = rest;
        v |= u32::from(x & 0x7F) << shift;
        if x < 0x80 {
            return Some(v);
        }
        shift += 7;
    }
}

/// Letters and digits, lowered, every mark taken off: `İ`, `ı` and `I` are
/// `i`, `ş` is `s`, and `é` written as `e` and a combining accent is `e`.
/// What it gives for a letter outside ASCII is kept, as there are few.
#[derive(Default)]
struct Fold {
    memo: HashMap<char, Box<str>>,
}

impl Fold {
    /// Each run of letters and digits in `text`, folded, given to `each`.
    fn each_word(&mut self, text: &str, word: &mut String, mut each: impl FnMut(&str)) {
        word.clear();
        for c in text.chars() {
            if c.is_ascii_alphanumeric() {
                word.push(c.to_ascii_lowercase());
            } else if c.is_ascii() {
                if !word.is_empty() {
                    each(word);
                    word.clear();
                }
            } else if is_mark(c) {
                // A combining mark belongs to the letter before it.
            } else if c.is_alphanumeric() {
                word.push_str(self.folded(c));
            } else if !word.is_empty() {
                each(word);
                word.clear();
            }
        }
        if !word.is_empty() {
            each(word);
        }
    }

    fn folded(&mut self, c: char) -> &str {
        self.memo.entry(c).or_insert_with(|| {
            let mut one = [0u8; 4];
            let nfd = DecomposingNormalizerBorrowed::new_nfd().normalize(c.encode_utf8(&mut one));
            let mut out = String::new();
            for base in nfd.chars().filter(|&b| !is_mark(b)) {
                let base = if base == 'ı' { 'i' } else { base };
                let upper = single(base.to_uppercase()).unwrap_or(base);
                out.push(single(upper.to_lowercase()).unwrap_or(upper));
            }
            out.into_boxed_str()
        })
    }
}

fn single(mut it: impl Iterator<Item = char>) -> Option<char> {
    match (it.next(), it.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

fn is_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(texts: &[&str]) -> Words {
        let mut w = Words::default();
        for (i, t) in texts.iter().enumerate() {
            w.add(place(0, i as u32), t);
        }
        w
    }

    fn lacking(w: &mut Words, n: usize, alternatives: &[&str]) -> Option<Vec<bool>> {
        let alternatives: Vec<String> = alternatives.iter().map(|s| s.to_string()).collect();
        let holding = w.holding(&alternatives)?;
        Some(
            (0..n)
                .map(|i| w.lacks(place(0, i as u32), &holding).unwrap())
                .collect(),
        )
    }

    #[test]
    fn a_piece_of_a_word_is_found_in_every_word_it_is_in() {
        let mut w = words(&[
            "Kira SÖZLEŞMESİ imzalandı.",
            "Sözleşmenin feshi",
            "dilekçe",
            "İSTANBUL ıhlamur",
        ]);
        assert_eq!(
            lacking(&mut w, 4, &["sözleşme"]).unwrap(),
            [false, false, true, true]
        );
        assert_eq!(
            lacking(&mut w, 4, &["LEŞME"]).unwrap(),
            [false, false, true, true]
        );
        assert_eq!(
            lacking(&mut w, 4, &["istanbul"]).unwrap(),
            [true, true, true, false]
        );
        assert_eq!(
            lacking(&mut w, 4, &["Ihlamur"]).unwrap(),
            [true, true, true, false]
        );
    }

    #[test]
    fn every_piece_must_be_there_and_any_alternative() {
        let mut w = words(&["icra dairesine", "icra", "dairesi", "tapu"]);
        assert_eq!(
            lacking(&mut w, 4, &["icra dairesi"]).unwrap(),
            [false, true, true, true]
        );
        assert_eq!(
            lacking(&mut w, 4, &["tapu", "icra"]).unwrap(),
            [false, false, true, false]
        );
        assert_eq!(lacking(&mut w, 4, &[" :: "]), None, "nothing to look for");
    }

    #[test]
    fn a_mark_written_apart_is_the_letter_with_it() {
        let mut w = words(&["s\u{0327}irket", "café", "cafe\u{0301}"]);
        assert_eq!(
            lacking(&mut w, 3, &["şirket"]).unwrap(),
            [false, true, true]
        );
        assert_eq!(
            lacking(&mut w, 3, &["sirket"]).unwrap(),
            [false, true, true]
        );
        assert_eq!(lacking(&mut w, 3, &["café"]).unwrap(), [true, false, false]);
    }

    #[test]
    fn a_moved_text_answers_at_its_new_place() {
        let mut w = words(&["alpha", "beta"]);
        w.moved(place(0, 1), place(7, 0));
        let holding = w.holding(&["beta".into()]).unwrap();
        assert_eq!(w.lacks(place(7, 0), &holding), Some(false));
        assert_eq!(w.lacks(place(0, 1), &holding), None);
        assert_eq!(w.lacks(place(0, 0), &holding), Some(true));
    }
}
