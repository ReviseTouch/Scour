//! EBML, the container Matroska is: ids and sizes as variable-length numbers,
//! and a segment's top level — what lies before its clusters, and what its
//! seek head points to after them.

use crate::read::Src;
use std::io::{self, Read, Seek};

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
pub(crate) const INFO: u32 = 0x1549_A966;
pub(crate) const TRACKS: u32 = 0x1654_AE6B;
pub(crate) const TAGS: u32 = 0x1254_C367;
pub(crate) const CUES: u32 = 0x1C53_BB6B;
const CLUSTER: u32 = 0x1F43_B675;
const MAX_ELEMENT: u64 = 16 << 20;

/// An id, its marker kept, and how many bytes it took.
pub(crate) fn id(b: &[u8]) -> Option<(u32, usize)> {
    let len = b.first()?.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    Some((
        b.get(..len)?.iter().fold(0, |n, &x| n << 8 | u32::from(x)),
        len,
    ))
}

/// A size, its marker taken off; `None` within for "unknown", all its bits set.
pub(crate) fn size(b: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut v = u64::from(first) & (0xFF >> len);
    for &x in b.get(1..len)? {
        v = v << 8 | u64::from(x);
    }
    Some(((v != (1u64 << (7 * len)) - 1).then_some(v), len))
}

/// The elements in a master element's body.
pub(crate) fn elements(b: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let (i, il) = id(b.get(pos..)?)?;
        let (s, sl) = size(b.get(pos + il..)?)?;
        let start = pos + il + sl;
        let end = s.map_or(b.len(), |s| start.saturating_add(s as usize).min(b.len()));
        let body = b.get(start..end)?;
        pos = end;
        Some((i, body))
    })
}

pub(crate) fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |n, &x| n << 8 | u64::from(x))
}

pub(crate) fn string(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').to_owned()
}

/// The element at `pos`: its id, its size, where its body starts.
pub(crate) fn header_at<R: Read + Seek>(
    src: &mut Src<R>,
    pos: u64,
) -> io::Result<Option<(u32, Option<u64>, u64)>> {
    let h = src.at(pos, 12)?;
    let Some((i, il)) = id(&h) else {
        return Ok(None);
    };
    let Some((s, sl)) = h.get(il..).and_then(size) else {
        return Ok(None);
    };
    Ok(Some((i, s, pos + (il + sl) as u64)))
}

/// A segment's top-level elements that were asked for, read whole.
pub(crate) struct Segment {
    /// Where its body starts: what cluster and seek positions count from.
    pub start: u64,
    pub parts: Vec<(u32, Vec<u8>)>,
}

/// The `wanted` elements of the file's segment: those before its first
/// cluster, then those its seek head points to. `None` when it is not Matroska.
pub(crate) fn segment<R: Read + Seek>(
    src: &mut Src<R>,
    wanted: &[u32],
) -> io::Result<Option<Segment>> {
    let Some((EBML, Some(len), at)) = header_at(src, 0)? else {
        return Ok(None);
    };
    let Some((SEGMENT, len, start)) = header_at(src, at + len)? else {
        return Ok(None);
    };
    let end = len.map_or(src.len, |l| (start + l).min(src.len));
    let (mut parts, mut seeks) = (Vec::new(), Vec::new());
    let mut pos = start;
    for _ in 0..256 {
        // A cluster, or an element of unknown size, ends what can be walked.
        match header_at(src, pos)? {
            Some((i, Some(size), data)) if i != CLUSTER && pos < end => {
                if size <= MAX_ELEMENT && (i == SEEK_HEAD || wanted.contains(&i)) {
                    let body = src.at(data, size as usize)?;
                    if i == SEEK_HEAD {
                        seeks.extend(seek_head(&body));
                    } else {
                        parts.push((i, body));
                    }
                }
                pos = data + size;
            }
            _ => break,
        }
    }
    for (i, rel) in seeks {
        if wanted.contains(&i)
            && !parts.iter().any(|(j, _)| *j == i)
            && let Some((j, Some(size), data)) = header_at(src, start + rel)?
            && j == i
            && size <= MAX_ELEMENT
        {
            parts.push((i, src.at(data, size as usize)?));
        }
    }
    Ok(Some(Segment { start, parts }))
}

/// Seek entries: an element's id and where it is from the segment's start.
fn seek_head(b: &[u8]) -> Vec<(u32, u64)> {
    elements(b)
        .filter(|(i, _)| *i == 0x4DBB)
        .filter_map(|(_, seek)| {
            let mut id = None;
            let mut at = None;
            for (i, v) in elements(seek) {
                match i {
                    0x53AB => id = Some(uint(v) as u32),
                    0x53AC => at = Some(uint(v)),
                    _ => {}
                }
            }
            id.zip(at)
        })
        .collect()
}
