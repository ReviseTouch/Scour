//! ASN.1 as DER and BER write it: a tag, a length, a body. What a
//! certificate, a key store and a signature are made of. Read from a slice,
//! never past it; an indefinite length is followed to its end mark.

/// One element: its tag byte, its body, and the whole of it as written.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tlv<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    pub whole: &'a [u8],
}

pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
pub(crate) const OCTETS: u8 = 0x04;
pub(crate) const OID: u8 = 0x06;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;

/// How deep an indefinite length is followed.
const MOST_DEPTH: usize = 32;

/// The first element of `b`, and what follows it.
pub(crate) fn read(b: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    read_at(b, 0)
}

fn read_at(b: &[u8], depth: usize) -> Option<(Tlv<'_>, &[u8])> {
    if depth > MOST_DEPTH {
        return None;
    }
    let mut tag = *b.first()?;
    let mut at = 1;
    // A tag past 30 runs on in bytes of its own: kept as unknown.
    if tag & 0x1f == 0x1f {
        while *b.get(at)? & 0x80 != 0 {
            at += 1;
        }
        at += 1;
        tag = (tag & 0xe0) | 0x1f;
    }
    let first = *b.get(at)?;
    at += 1;
    if first == 0x80 {
        // Indefinite: the children run to two zero bytes.
        if tag & 0x20 == 0 {
            return None;
        }
        let start = at;
        let mut rest = &b[at..];
        loop {
            if rest.starts_with(&[0, 0]) {
                let end = b.len() - rest.len();
                return Some((
                    Tlv {
                        tag,
                        body: &b[start..end],
                        whole: &b[..end + 2],
                    },
                    &rest[2..],
                ));
            }
            let (_, next) = read_at(rest, depth + 1)?;
            rest = next;
        }
    }
    let len = if first < 0x80 {
        usize::from(first)
    } else {
        let n = usize::from(first & 0x7f);
        if n > 4 {
            return None;
        }
        let bytes = b.get(at..at + n)?;
        at += n;
        bytes.iter().fold(0usize, |v, &x| (v << 8) | usize::from(x))
    };
    let end = at.checked_add(len)?;
    let body = b.get(at..end)?;
    Some((
        Tlv {
            tag,
            body,
            whole: &b[..end],
        },
        &b[end..],
    ))
}

impl<'a> Tlv<'a> {
    /// The elements inside, in order.
    pub fn children(&self) -> Vec<Tlv<'a>> {
        let mut out = Vec::new();
        let mut rest = self.body;
        while !rest.is_empty() {
            match read(rest) {
                Some((t, next)) => {
                    out.push(t);
                    rest = next;
                }
                None => break,
            }
        }
        out
    }

    /// Its body read as one element: an explicitly tagged value's inside.
    pub fn inner(&self) -> Option<Tlv<'a>> {
        read(self.body).map(|(t, _)| t)
    }

    pub fn is(&self, tag: u8) -> bool {
        self.tag == tag
    }

    /// An object identifier, dotted.
    pub fn oid(&self) -> Option<String> {
        if self.tag != OID || self.body.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        let mut v: u64 = 0;
        for (i, &x) in self.body.iter().enumerate() {
            v = (v << 7) | u64::from(x & 0x7f);
            if x & 0x80 == 0 {
                if parts.is_empty() {
                    let first = (v / 40).min(2);
                    parts.push(first);
                    parts.push(v - first * 40);
                } else {
                    parts.push(v);
                }
                v = 0;
            } else if i + 1 == self.body.len() || v > u64::MAX >> 8 {
                return None;
            }
        }
        Some(
            parts
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("."),
        )
    }

    /// A small integer.
    pub fn number(&self) -> Option<u64> {
        if self.tag != INTEGER || self.body.is_empty() {
            return None;
        }
        let b = self.body.strip_prefix(&[0]).unwrap_or(self.body);
        if b.len() > 8 {
            return None;
        }
        Some(b.iter().fold(0u64, |v, &x| (v << 8) | u64::from(x)))
    }

    /// An integer's width in bits: an RSA key's size.
    pub fn bits(&self) -> usize {
        let b = self.body;
        let skip = b.iter().take_while(|&&x| x == 0).count();
        let Some(&top) = b.get(skip) else { return 0 };
        (b.len() - skip - 1) * 8 + (8 - top.leading_zeros() as usize)
    }

    /// An octet string's bytes, joined from its pieces when BER cut it up.
    pub fn octets(&self) -> Option<Vec<u8>> {
        match self.tag {
            OCTETS => Some(self.body.to_vec()),
            0x24 => {
                let mut out = Vec::new();
                for c in self.children() {
                    out.extend(c.octets()?);
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// A text, in whichever of ASN.1's string kinds it is written.
    pub fn text(&self) -> Option<String> {
        let b = self.body;
        Some(match self.tag {
            0x0c | 0x12 | 0x13 | 0x16 | 0x1a => String::from_utf8_lossy(b).into_owned(),
            0x14 => b.iter().map(|&c| char::from(c)).collect(),
            0x1e => {
                let units: Vec<u16> = b
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            0x1c => b
                .as_chunks::<4>()
                .0
                .iter()
                .filter_map(|c| char::from_u32(u32::from_be_bytes(*c)))
                .collect(),
            _ => return None,
        })
    }

    /// A time, UTC or generalized, as seconds since 1970.
    pub fn time(&self) -> Option<i64> {
        let t = std::str::from_utf8(self.body).ok()?;
        let full = match self.tag {
            0x17 => {
                let yy: i64 = t.get(0..2)?.parse().ok()?;
                let century = if yy >= 50 { "19" } else { "20" };
                format!("{century}{t}")
            }
            0x18 => t.to_owned(),
            _ => return None,
        };
        crate::facts::iso_seconds(&full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_are_read_definite_and_indefinite() {
        // SEQUENCE { OID 1.2.840.113549.1.1.11, INTEGER 65537 }
        let b = [
            0x30, 0x10, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b, 0x02,
            0x03, 0x01, 0x00, 0x01,
        ];
        let (seq, rest) = read(&b).unwrap();
        assert!(rest.is_empty());
        let c = seq.children();
        assert_eq!(c[0].oid().unwrap(), "1.2.840.113549.1.1.11");
        assert_eq!(c[1].number(), Some(65537));
        assert_eq!(c[1].bits(), 17);
        // The same, indefinite, and an octet string in two pieces.
        let b = [
            0x30, 0x80, 0x24, 0x80, 0x04, 0x01, b'a', 0x04, 0x01, b'b', 0, 0, 0, 0, 0x05, 0x00,
        ];
        let (seq, rest) = read(&b).unwrap();
        assert_eq!(rest, [0x05, 0x00]);
        assert_eq!(seq.children()[0].octets().unwrap(), b"ab");
        let t = Tlv {
            tag: 0x17,
            body: b"240501081233Z",
            whole: &[],
        };
        assert_eq!(t.time(), Some(1_714_551_153));
        assert!(read(&[0x30, 0x05, 0x01]).is_none());
    }
}
