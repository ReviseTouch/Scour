//! LZX, as Microsoft's compiled help keeps its pages: a frame of 32 KiB
//! after another, each starting at an address the file lists, the decoder
//! started afresh every few frames. Read as libmspack reads it — Huffman
//! trees sent as changes to the last block's, three recent offsets kept —
//! into one growing output that is its own window.

/// A tree's longest code.
const LONGEST: usize = 16;
const MIN_MATCH: usize = 2;
const PRIMARY_LENGTHS: u16 = 7;
const SECONDARY_LENGTHS: usize = 249;
const PRETREE: usize = 20;
const ALIGNED: usize = 8;

const VERBATIM: u32 = 1;
const ALIGNED_BLOCK: u32 = 2;
const UNCOMPRESSED: u32 = 3;

/// Extra bits each position slot is followed by, and where it starts.
fn slots() -> ([u8; 51], [u32; 51]) {
    let mut extra = [0u8; 51];
    let mut base = [0u32; 51];
    let mut j = 0u8;
    let mut i = 0;
    while i < 50 {
        extra[i] = j;
        extra[i + 1] = j;
        if i != 0 && j < 17 {
            j += 1;
        }
        i += 2;
    }
    extra[50] = 17;
    let mut at = 0u32;
    for k in 0..51 {
        base[k] = at;
        at += 1 << extra[k];
    }
    (extra, base)
}

/// Bits read sixteen at a time, little-endian words, each from its top bit.
struct Bits<'a> {
    data: &'a [u8],
    /// The next word not yet in `buf`.
    pos: usize,
    buf: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits {
            data,
            pos: 0,
            buf: 0,
            n: 0,
        }
    }

    fn fill(&mut self) {
        while self.n <= 48 {
            let w = match self.data.get(self.pos..self.pos + 2) {
                Some(b) => u64::from(u16::from_le_bytes([b[0], b[1]])),
                None => 0,
            };
            self.pos += 2;
            self.buf |= w << (48 - self.n);
            self.n += 16;
        }
    }

    fn read(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        self.fill();
        let v = (self.buf >> (64 - k)) as u32;
        self.buf <<= k;
        self.n -= k;
        v
    }

    fn bit(&mut self) -> u32 {
        self.read(1)
    }

    /// Read past the end by more than a block's padding: the stream is cut.
    fn overrun(&self) -> bool {
        self.pos > self.data.len() + 8
    }

    /// To the byte after the word the last bit read was in — one more word
    /// when it ended one, as an uncompressed block is laid.
    fn align(&mut self) {
        // What is left of the word being read is dropped; when none is, the
        // next word is padding.
        let next = self.pos.saturating_sub(2 * (self.n / 16) as usize);
        self.pos = if self.n.is_multiple_of(16) {
            next + 2
        } else {
            next
        };
        self.buf = 0;
        self.n = 0;
    }

    fn bytes(&mut self, k: usize) -> Option<&'a [u8]> {
        let s = self.data.get(self.pos..self.pos + k)?;
        self.pos += k;
        Some(s)
    }
}

/// A canonical Huffman code, read a bit at a time as `puff` reads one.
#[derive(Default)]
struct Tree {
    counts: [u16; LONGEST + 1],
    symbols: Vec<u16>,
}

impl Tree {
    fn new(lens: &[u8]) -> Result<Tree, String> {
        let mut t = Tree::default();
        for &l in lens {
            t.counts[usize::from(l)] += 1;
        }
        t.counts[0] = 0;
        let mut left = 1i32;
        for &count in &t.counts[1..] {
            left = (left << 1) - i32::from(count);
            if left < 0 {
                return Err("an over-full code".into());
            }
        }
        let mut offs = [0u16; LONGEST + 2];
        for l in 1..=LONGEST {
            offs[l + 1] = offs[l] + t.counts[l];
        }
        t.symbols = vec![0; usize::from(offs[LONGEST + 1])];
        for (s, &l) in lens.iter().enumerate() {
            if l != 0 {
                t.symbols[usize::from(offs[usize::from(l)])] = s as u16;
                offs[usize::from(l)] += 1;
            }
        }
        Ok(t)
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..=LONGEST {
            code |= bits.bit() as i32;
            let count = i32::from(self.counts[l]);
            if code - first < count {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("no such code".into())
    }
}

/// The decoder's state, carried from one frame to the next until a reset.
pub(crate) struct Lzx {
    window: usize,
    slots: usize,
    r: [u32; 3],
    main_lens: Vec<u8>,
    length_lens: Vec<u8>,
    main: Tree,
    length: Tree,
    aligned: Tree,
    block_type: u32,
    block_length: usize,
    block_remaining: usize,
    header_read: bool,
    extra: [u8; 51],
    base: [u32; 51],
}

impl Lzx {
    /// A decoder for a window of `2^bits` bytes, 15 to 21.
    pub fn new(bits: u32) -> Option<Lzx> {
        let count = match bits {
            15 => 30,
            16 => 32,
            17 => 34,
            18 => 36,
            19 => 38,
            20 => 42,
            21 => 50,
            _ => return None,
        };
        let (extra, base) = slots();
        let mut l = Lzx {
            window: 1 << bits,
            slots: count,
            r: [1; 3],
            main_lens: vec![0; 256 + count * 8],
            length_lens: vec![0; SECONDARY_LENGTHS],
            main: Tree::default(),
            length: Tree::default(),
            aligned: Tree::default(),
            block_type: 0,
            block_length: 0,
            block_remaining: 0,
            header_read: false,
            extra,
            base,
        };
        l.reset();
        Some(l)
    }

    /// Started afresh, as at every reset interval.
    pub fn reset(&mut self) {
        self.r = [1; 3];
        self.main_lens.fill(0);
        self.length_lens.fill(0);
        self.block_type = 0;
        self.block_length = 0;
        self.block_remaining = 0;
        self.header_read = false;
    }

    /// One frame: `input`, its compressed bytes, decoded to `len` more bytes
    /// of `out`, which holds all that came before it.
    pub fn frame(&mut self, input: &[u8], len: usize, out: &mut Vec<u8>) -> Result<(), String> {
        let mut bits = Bits::new(input);
        if !self.header_read {
            // A translation of x86 calls, which compiled help never asks for.
            if bits.bit() == 1 {
                bits.read(16);
                bits.read(16);
            }
            self.header_read = true;
        }
        let target = out.len() + len;
        while out.len() < target {
            if self.block_remaining == 0 {
                self.block(&mut bits)?;
            }
            let run = self.block_remaining.min(target - out.len());
            let start = out.len();
            if self.block_type == UNCOMPRESSED {
                out.extend_from_slice(bits.bytes(run).ok_or("a stored block cut short")?);
                self.block_remaining -= run;
                if self.block_remaining == 0 && self.block_length % 2 == 1 {
                    bits.bytes(1);
                }
                continue;
            }
            while out.len() - start < run {
                self.symbol(&mut bits, out)?;
                if bits.overrun() {
                    return Err("the stream is cut".into());
                }
            }
            let made = out.len() - start;
            if made > self.block_remaining {
                return Err("a match ran past its block".into());
            }
            self.block_remaining -= made;
        }
        // A match may run into the next frame; what is past this one is the
        // next frame's start, already written.
        Ok(())
    }

    fn block(&mut self, bits: &mut Bits<'_>) -> Result<(), String> {
        self.block_type = bits.read(3);
        let hi = bits.read(16) as usize;
        let lo = bits.read(8) as usize;
        self.block_length = (hi << 8) | lo;
        self.block_remaining = self.block_length;
        match self.block_type {
            ALIGNED_BLOCK | VERBATIM => {
                if self.block_type == ALIGNED_BLOCK {
                    let lens: Vec<u8> = (0..ALIGNED).map(|_| bits.read(3) as u8).collect();
                    self.aligned = Tree::new(&lens)?;
                }
                let mut lens = std::mem::take(&mut self.main_lens);
                read_lens(bits, &mut lens, 0, 256)?;
                read_lens(bits, &mut lens, 256, 256 + self.slots * 8)?;
                self.main = Tree::new(&lens)?;
                self.main_lens = lens;
                let mut lens = std::mem::take(&mut self.length_lens);
                read_lens(bits, &mut lens, 0, SECONDARY_LENGTHS)?;
                self.length = Tree::new(&lens)?;
                self.length_lens = lens;
            }
            UNCOMPRESSED => {
                bits.align();
                let r = bits.bytes(12).ok_or("a stored block cut short")?;
                for k in 0..3 {
                    self.r[k] =
                        u32::from_le_bytes(r[k * 4..k * 4 + 4].try_into().unwrap_or_default());
                }
            }
            _ => return Err(format!("no block of type {}", self.block_type)),
        }
        if self.block_length == 0 {
            return Err("an empty block".into());
        }
        Ok(())
    }

    fn symbol(&mut self, bits: &mut Bits<'_>, out: &mut Vec<u8>) -> Result<(), String> {
        let sym = self.main.decode(bits)?;
        if sym < 256 {
            out.push(sym as u8);
            return Ok(());
        }
        let sym = sym - 256;
        let mut len = usize::from(sym & 7);
        if sym & 7 == PRIMARY_LENGTHS {
            len += usize::from(self.length.decode(bits)?);
        }
        len += MIN_MATCH;
        let slot = usize::from(sym >> 3);
        let offset = match slot {
            0 => self.r[0],
            1 => {
                self.r.swap(0, 1);
                self.r[0]
            }
            2 => {
                self.r.swap(0, 2);
                self.r[0]
            }
            _ => {
                let extra = u32::from(*self.extra.get(slot).ok_or("no such slot")?);
                let base = self.base[slot] - 2;
                let o = if self.block_type == ALIGNED_BLOCK && extra >= 3 {
                    base + (bits.read(extra - 3) << 3) + u32::from(self.aligned.decode(bits)?)
                } else {
                    base + bits.read(extra)
                };
                self.r = [o, self.r[0], self.r[1]];
                o
            }
        };
        let o = offset as usize;
        if o == 0 || o > out.len() || o > self.window {
            return Err("a match before the start".into());
        }
        let from = out.len() - o;
        if o >= len {
            out.extend_from_within(from..from + len);
        } else {
            for k in 0..len {
                let b = out[from + k];
                out.push(b);
            }
        }
        Ok(())
    }
}

/// Lengths `first..last` of a tree, sent as changes to the last ones through
/// a small tree of their own.
fn read_lens(
    bits: &mut Bits<'_>,
    lens: &mut [u8],
    first: usize,
    last: usize,
) -> Result<(), String> {
    let pre: Vec<u8> = (0..PRETREE).map(|_| bits.read(4) as u8).collect();
    let pre = Tree::new(&pre)?;
    let last = last.min(lens.len());
    let mut x = first;
    let delta = |old: u8, z: u16| -> u8 { ((i32::from(old) - i32::from(z)).rem_euclid(17)) as u8 };
    while x < last {
        match pre.decode(bits)? {
            17 => {
                let y = bits.read(4) as usize + 4;
                lens[x..(x + y).min(last)].fill(0);
                x += y;
            }
            18 => {
                let y = bits.read(5) as usize + 20;
                lens[x..(x + y).min(last)].fill(0);
                x += y;
            }
            19 => {
                let y = bits.read(1) as usize + 4;
                let z = pre.decode(bits)?;
                let v = delta(lens[x], z);
                lens[x..(x + y).min(last)].fill(v);
                x += y;
            }
            z => {
                lens[x] = delta(lens[x], z);
                x += 1;
            }
        }
        if bits.overrun() {
            return Err("the stream is cut".into());
        }
    }
    Ok(())
}
