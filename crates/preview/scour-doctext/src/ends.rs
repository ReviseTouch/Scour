//! A file by its two ends: all of a small one, the start and the end of one
//! too large to be sent whole. What a program or a data file says of itself
//! is at one of them; its bulk is between.

/// Which way a number's bytes run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Little,
    Big,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Ends<'a> {
    head: &'a [u8],
    tail: &'a [u8],
    /// Where the tail starts in the file.
    from: u64,
    len: u64,
}

impl<'a> Ends<'a> {
    pub fn whole(bytes: &'a [u8]) -> Ends<'a> {
        Ends {
            head: bytes,
            tail: &[],
            from: bytes.len() as u64,
            len: bytes.len() as u64,
        }
    }

    /// `bytes` of a file `len` long: all of it, or as much of its start as of
    /// its end.
    pub fn of(bytes: &'a [u8], len: u64) -> Ends<'a> {
        if bytes.len() as u64 >= len {
            return Ends::whole(bytes);
        }
        let (head, tail) = bytes.split_at(bytes.len() / 2);
        Ends {
            head,
            tail,
            from: len - tail.len() as u64,
            len,
        }
    }

    /// The file's length, all of it here or not.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn head(&self) -> &'a [u8] {
        self.head
    }

    /// The end of a large file; nothing of one that is all in the head.
    pub fn last(&self) -> &'a [u8] {
        self.tail
    }

    /// What there is from `at` on, up to where this end stops.
    pub fn after(&self, at: u64) -> &'a [u8] {
        if at < self.head.len() as u64 {
            &self.head[at as usize..]
        } else if at >= self.from && at < self.len {
            &self.tail[(at - self.from) as usize..]
        } else {
            &[]
        }
    }

    /// `n` bytes at `at`, if this end holds them all.
    pub fn get(&self, at: u64, n: usize) -> Option<&'a [u8]> {
        if n == 0 {
            return Some(&[]);
        }
        self.after(at).get(..n)
    }

    pub fn u8(&self, at: u64) -> Option<u8> {
        self.after(at).first().copied()
    }

    pub fn u16(&self, at: u64, order: Order) -> Option<u16> {
        let b: [u8; 2] = self.get(at, 2)?.try_into().ok()?;
        Some(match order {
            Order::Little => u16::from_le_bytes(b),
            Order::Big => u16::from_be_bytes(b),
        })
    }

    pub fn u32(&self, at: u64, order: Order) -> Option<u32> {
        let b: [u8; 4] = self.get(at, 4)?.try_into().ok()?;
        Some(match order {
            Order::Little => u32::from_le_bytes(b),
            Order::Big => u32::from_be_bytes(b),
        })
    }

    pub fn u64(&self, at: u64, order: Order) -> Option<u64> {
        let b: [u8; 8] = self.get(at, 8)?.try_into().ok()?;
        Some(match order {
            Order::Little => u64::from_le_bytes(b),
            Order::Big => u64::from_be_bytes(b),
        })
    }

    /// The text at `at` up to its NUL, at most `most` bytes of it.
    pub fn text(&self, at: u64, most: usize) -> Option<String> {
        let b = self.after(at);
        let b = &b[..b.len().min(most)];
        let end = memchr::memchr(0, b).unwrap_or(b.len());
        (!b.is_empty()).then(|| String::from_utf8_lossy(&b[..end]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_file_is_read_from_both_ends() {
        let whole: Vec<u8> = (0..100).collect();
        let sent: Vec<u8> = whole[..10].iter().chain(&whole[90..]).copied().collect();
        let e = Ends::of(&sent, 100);
        assert!(!e.last().is_empty());
        assert_eq!(e.get(8, 2), Some(&[8, 9][..]));
        assert_eq!(e.get(8, 3), None, "it stops where the head does");
        assert_eq!(e.after(50), b"");
        assert_eq!(e.u16(90, Order::Big), Some(0x5a5b));
        assert_eq!(e.get(99, 1), Some(&[99][..]));
        assert_eq!(e.get(100, 1), None);
        assert_eq!(e.get(u64::MAX, 4), None);
        let e = Ends::of(&whole, 100);
        assert!(e.last().is_empty());
        assert_eq!(e.u32(96, Order::Little), Some(0x6362_6160));
    }
}
