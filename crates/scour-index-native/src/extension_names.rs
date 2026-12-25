//! What each group of a segment's extension order is an extension of: read off
//! one row's name a group, and once, a segment's rows never changing. Read at
//! every count, 10,132 groups mapped up to 178 MB of names.

use crate::extension_order::{ExtensionOrder, extension};
use crate::parts::shared;
use crate::search::{Segment, folded_extension};

/// The folded extension of every group, in the order's own: some fourteen
/// bytes a group.
#[derive(Debug, Default)]
pub(crate) struct ExtensionNames {
    /// The position each group starts at.
    starts: Vec<u32>,
    /// Where each group's extension ends in `text`.
    ends: Vec<u32>,
    text: String,
}

impl ExtensionNames {
    pub(crate) fn read(seg: &Segment<'_>, order: &ExtensionOrder<'_>) -> ExtensionNames {
        let parts = shared(order.chunks(), |stretches| {
            let mut found: Vec<(u32, String)> = Vec::new();
            while let Some(chunks) = stretches.next() {
                order.starts_in(chunks, |at, row| {
                    let name = row.and_then(|row| seg.folded.get(row as usize));
                    let name = name.unwrap_or_default().as_bytes();
                    // Only the first group can be of rows with no extension,
                    // some of them ending in what is too long to be one.
                    let ext = match row {
                        Some(row) if at == 0 => folded_extension(seg, row as usize, name),
                        _ => extension(name),
                    };
                    found.push((at, String::from_utf8_lossy(ext).into_owned()));
                });
            }
            found
        });
        let mut found = parts.concat();
        found.sort_unstable_by_key(|&(at, _)| at);
        let mut names = ExtensionNames {
            starts: Vec::with_capacity(found.len()),
            ends: Vec::with_capacity(found.len()),
            text: String::with_capacity(found.iter().map(|(_, ext)| ext.len()).sum()),
        };
        for (at, ext) in found {
            names.text.push_str(&ext);
            names.starts.push(at);
            names.ends.push(names.text.len() as u32);
        }
        names
    }

    /// The extension of the group position `at` of the order is in; empty for
    /// rows without one.
    pub(crate) fn at(&self, at: u32) -> &str {
        let after = self.starts.partition_point(|&start| start <= at);
        let Some(group) = after.checked_sub(1) else {
            return "";
        };
        let from = group.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.text[from as usize..self.ends[group] as usize]
    }
}

#[cfg(test)]
mod tests;
