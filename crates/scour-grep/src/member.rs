//! Single-pass evaluation of [`Expr`] over extracted document words or a
//! compressed `.zip` member stream, sharing the scanner's encoding, excerpt
//! and multi-term highlighting rules.

use flate2::{Decompress, FlushDecompress, Status};
use memchr::{memchr_iter, memrchr};

use crate::excerpt::{Hit, Kind, around};
use crate::expr::Expr;
use crate::pattern::Pattern;
use crate::scan::{Options, Outcome};

const WINDOW: usize = 256 << 10;
const KEEP: usize = 32 << 10;
const MAX_STREAM_UNCOMP: usize = 64 << 20;

impl Expr {
    /// Match all `must` and `forbid` clauses against already-extracted UTF-8 text.
    pub fn match_words(&self, words: &str, options: &Options) -> Option<Vec<Hit>> {
        if let Some(forbid) = &self.forbid {
            let pat = forbid.for_words();
            if pat.finds(Kind::Text, words.as_bytes()).next().is_some() {
                return None;
            }
        }
        if self.must.is_empty() {
            return Some(Vec::new());
        }
        let cap = options.hits_per_file;
        let mut hits = Vec::new();
        for pat in &self.must {
            let p = pat.for_words();
            let mut matched = false;
            let (mut counted_to, mut nl) = (0usize, 0u64);
            for (start, end) in p.finds(Kind::Text, words.as_bytes()) {
                matched = true;
                if cap > 0 && hits.len() >= cap {
                    break;
                }
                nl += memchr_iter(b'\n', &words.as_bytes()[counted_to..start]).count() as u64;
                counted_to = start;
                let line = Some(nl + 1);
                if hits.iter().any(|h: &Hit| h.line == line) {
                    continue;
                }
                let (text, at) = around(words.as_bytes(), start, end, Kind::Text, options.excerpt);
                hits.push(Hit {
                    offset: start as u64,
                    line,
                    text,
                    at,
                    marks: vec![at],
                    text_len: Some(words.len() as u64),
                });
            }
            if !matched {
                return None;
            }
        }
        hits.sort_by_key(|h| (h.line, h.offset));
        let mut wrapped = [Outcome::Found { hits, more: false }];
        self.mark_every(&mut wrapped);
        match wrapped.into_iter().next() {
            Some(Outcome::Found { hits, .. }) => Some(hits),
            _ => None,
        }
    }

    /// Stream-evaluate `Expr` on a stored (`0`) or deflated (`8`) ZIP member.
    pub fn match_compressed(
        &self,
        method: u16,
        comp: &[u8],
        options: &Options,
        inflate: &mut Decompress,
        scratch: &mut Vec<u8>,
    ) -> Option<Vec<Hit>> {
        let mut state = StreamState::new(self.must.len());
        match method {
            0 => {
                let kind = Kind::sniff(comp);
                if kind == Kind::Binary && !options.binary {
                    return None;
                }
                if !self.feed_chunk(comp, comp.len(), true, 0, 0, kind, options, &mut state) {
                    return None;
                }
            }
            8 => {
                if !self.inflate_stream(comp, options, inflate, scratch, &mut state) {
                    return None;
                }
            }
            _ => return None,
        }
        if !state.all_seen() {
            return None;
        }
        state.hits.sort_by_key(|h| (h.line, h.offset));
        let mut wrapped = [Outcome::Found {
            hits: state.hits,
            more: false,
        }];
        self.mark_every(&mut wrapped);
        match wrapped.into_iter().next() {
            Some(Outcome::Found { hits, .. }) => Some(hits),
            _ => None,
        }
    }

    fn inflate_stream(
        &self,
        comp: &[u8],
        options: &Options,
        inflate: &mut Decompress,
        scratch: &mut Vec<u8>,
        state: &mut StreamState,
    ) -> bool {
        inflate.reset(false);
        if scratch.len() < WINDOW {
            scratch.resize(WINDOW, 0);
        }
        let (mut in_pos, mut filled, mut spent) = (0usize, 0usize, 0usize);
        let (mut base, mut lines_before) = (0u64, 0u64);
        let mut kind: Option<Kind> = None;

        loop {
            let mut eof = false;
            while filled < WINDOW {
                let (b_in, b_out) = (inflate.total_in(), inflate.total_out());
                let st = inflate.decompress(
                    &comp[in_pos..],
                    &mut scratch[filled..WINDOW],
                    FlushDecompress::None,
                );
                let c_in = (inflate.total_in() - b_in) as usize;
                let c_out = (inflate.total_out() - b_out) as usize;
                in_pos += c_in;
                filled += c_out;
                spent += c_out;
                match st {
                    Ok(Status::StreamEnd) => {
                        eof = true;
                        break;
                    }
                    Ok(_) if (c_in == 0 && c_out == 0) || spent >= MAX_STREAM_UNCOMP => {
                        eof = true;
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => return false,
                }
            }
            if filled == 0 {
                break;
            }
            let hay = &scratch[..filled];
            let k = *kind.get_or_insert_with(|| Kind::sniff(hay));
            if k == Kind::Binary && !options.binary {
                return false;
            }
            let cut = if eof {
                filled
            } else {
                let floor = filled.saturating_sub(KEEP);
                match memrchr(b'\n', hay) {
                    Some(i) if k == Kind::Text && i + 1 >= floor => i + 1,
                    _ => floor,
                }
            };
            if !self.feed_chunk(hay, cut, eof, base, lines_before, k, options, state) {
                return false;
            }
            let enough_hits =
                options.hits_per_file == 0 || state.hits.len() >= options.hits_per_file;
            if eof || (self.forbid.is_none() && state.all_seen() && enough_hits) {
                break;
            }
            if k == Kind::Text {
                lines_before += memchr_iter(b'\n', &hay[..cut]).count() as u64;
            }
            scratch.copy_within(cut..filled, 0);
            filled -= cut;
            base += cut as u64;
        }
        kind.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn feed_chunk(
        &self,
        hay: &[u8],
        cut: usize,
        eof: bool,
        base: u64,
        lines_before: u64,
        kind: Kind,
        options: &Options,
        state: &mut StreamState,
    ) -> bool {
        if let Some(forbid) = &self.forbid
            && forbid.finds(kind, hay).any(|(start, _)| eof || start < cut)
        {
            return false;
        }
        for (idx, pat) in self.must.iter().enumerate() {
            collect_clause(
                pat,
                idx,
                hay,
                cut,
                eof,
                base,
                lines_before,
                kind,
                options,
                state,
            );
        }
        true
    }
}

struct StreamState {
    seen: Vec<bool>,
    hits: Vec<Hit>,
}

impl StreamState {
    fn new(clauses: usize) -> Self {
        Self {
            seen: vec![false; clauses],
            hits: Vec::new(),
        }
    }

    fn all_seen(&self) -> bool {
        self.seen.iter().all(|&s| s)
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_clause(
    pat: &Pattern,
    idx: usize,
    hay: &[u8],
    cut: usize,
    eof: bool,
    base: u64,
    lines_before: u64,
    kind: Kind,
    options: &Options,
    state: &mut StreamState,
) {
    let cap = options.hits_per_file;
    let (mut counted_to, mut nl) = (0usize, lines_before);
    for (start, end) in pat.finds(kind, hay) {
        if start >= cut && !eof {
            break;
        }
        state.seen[idx] = true;
        if cap == 0 || state.hits.len() >= cap {
            break;
        }
        let line = if kind == Kind::Text {
            nl += memchr_iter(b'\n', &hay[counted_to..start]).count() as u64;
            counted_to = start;
            Some(nl + 1)
        } else {
            None
        };
        if line.is_some() && state.hits.iter().any(|h| h.line == line) {
            continue;
        }
        let (text, at) = around(hay, start, end, kind, options.excerpt);
        state.hits.push(Hit {
            offset: base + start as u64,
            line,
            text,
            at,
            marks: vec![at],
            text_len: None,
        });
    }
}
