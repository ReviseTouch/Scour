//! A Windows program's version resource: the strings its maker wrote about
//! it, by name, in the first language it has them in.

/// `VS_VERSIONINFO`'s strings: `ProductName`, `FileVersion`, ….
pub(super) fn strings(b: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // The root holds the fixed numbers, then blocks; the strings are in one
    // of them, a table a language.
    let Some(root) = Node::at(b, 0) else {
        return out;
    };
    for block in root.children() {
        if block.key == "StringFileInfo" {
            for table in block.children() {
                if out.is_empty() {
                    out = table
                        .children()
                        .map(|s| (s.key.clone(), s.words()))
                        .filter(|(_, v)| !v.trim().is_empty())
                        .collect();
                }
            }
        }
    }
    out
}

/// A length, a value's length and kind, a name, a value, and nodes inside.
struct Node<'a> {
    b: &'a [u8],
    key: String,
    /// Where the value starts, and how many bytes it is.
    value: (usize, usize),
}

impl<'a> Node<'a> {
    fn at(b: &'a [u8], at: usize) -> Option<Node<'a>> {
        let b = b.get(at..)?;
        let u16_at = |i: usize| {
            Some(usize::from(u16::from_le_bytes([
                *b.get(i)?,
                *b.get(i + 1)?,
            ])))
        };
        let len = u16_at(0)?;
        let b = b.get(..len).filter(|b| b.len() >= 6)?;
        let (count, text) = (u16_at(2)?, u16_at(4)? == 1);
        let key = wide(&b[6..]);
        let after = aligned(6 + (key.encode_utf16().count() + 1) * 2);
        let bytes = if text { count * 2 } else { count };
        Some(Node {
            b,
            key,
            value: (after, bytes),
        })
    }

    fn words(&self) -> String {
        let (at, n) = self.value;
        let end = self.b.len().min(at + n);
        self.b.get(at..end).map(wide).unwrap_or_default()
    }

    fn children(&self) -> impl Iterator<Item = Node<'a>> + use<'a> {
        let b = self.b;
        let mut at = aligned(self.value.0 + self.value.1);
        std::iter::from_fn(move || {
            let node = Node::at(b, at)?;
            at = aligned(at + node.b.len());
            Some(node)
        })
        .take(256)
    }
}

fn aligned(at: usize) -> usize {
    at.next_multiple_of(4)
}

/// UTF-16 up to its NUL.
pub(super) fn wide(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// One node written as Windows writes it, for the tests of what reads it.
#[cfg(test)]
pub(super) fn node(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 6];
    let count = if text { value.len() / 2 } else { value.len() };
    b[2..4].copy_from_slice(&(count as u16).to_le_bytes());
    b[4..6].copy_from_slice(&u16::from(text).to_le_bytes());
    b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    b.resize(aligned(b.len()), 0);
    b.extend(value);
    for c in children {
        b.resize(aligned(b.len()), 0);
        b.extend(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

#[cfg(test)]
pub(super) fn resource(strings: &[(&str, &str)]) -> Vec<u8> {
    let strings: Vec<Vec<u8>> = strings
        .iter()
        .map(|(k, v)| {
            let v: Vec<u8> = v
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            node(k, &v, true, &[])
        })
        .collect();
    let table = node("041f04b0", &[], true, &strings);
    node(
        "VS_VERSION_INFO",
        &[0; 52],
        false,
        &[node("StringFileInfo", &[], true, &[table])],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_makers_strings_are_read_by_name() {
        let b = resource(&[("CompanyName", "Örnek A.Ş."), ("FileVersion", "1.2.3")]);
        assert_eq!(
            strings(&b),
            [
                ("CompanyName".into(), "Örnek A.Ş.".into()),
                ("FileVersion".into(), "1.2.3".into())
            ]
        );
        for cut in 0..b.len() {
            strings(&b[..cut]);
        }
    }
}
