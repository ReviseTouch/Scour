//! A file that is neither text nor a document, by what its own bytes say it
//! is: a program, a compiled part of one, a file packed on its own, a
//! compound file, a font for a page, a model, a machine's own package, a
//! locked file, or — when nothing here knows it — what can be seen in it.

use scour_flow::Flow;

use crate::ends::Ends;

type Reader = fn(&Ends) -> Option<Result<Flow, String>>;

/// The readers told apart by a file's first bytes, or its last.
const READERS: &[Reader] = &[
    crate::program::flow,
    crate::compound::flow,
    by_its_name,
    crate::woff::flow,
    crate::catalogue::flow,
    crate::sealed::flow,
    crate::profile::flow,
    crate::boxes::flow,
    crate::data::flow,
    // Last: a network's file says least of what it is.
    crate::weights::flow,
];

/// What can be shown of a file `len` bytes long, from `bytes`: all of it, or
/// as much of its start as of its end. Always something: a file its reader
/// finds broken is shown as an unknown one is.
pub fn seen(bytes: &[u8], len: u64) -> Flow {
    let b = Ends::of(bytes, len);
    match crate::packed::flow(&b) {
        Some(Ok(flow)) => flow,
        _ => unpacked(&b),
    }
}

/// A document some reader draws by its extension, under another name or none:
/// read as what its bytes say.
fn by_its_name(b: &Ends) -> Option<Result<Flow, String>> {
    let head = b.head();
    let extension = match head {
        [b'b', b'p', b'l', b'i', b's', b't', b'0', b'0', ..] => "plist",
        [0, 1, 0, 0, 0, tables, ..] if (1..64).contains(tables) => "ttf",
        [b'O', b'T', b'T', b'O', ..]
        | [b't', b't', b'c', b'f', ..]
        | [b't', b'r', b'u', b'e', ..] => "ttf",
        [b'M', b'T', b'h', b'd', 0, 0, 0, 6, ..] => "mid",
        [b'g', b'l', b'T', b'F', 1 | 2, ..] => "glb",
        [b'I', b'T', b'S', b'F', ..] => "chm",
        [0x4c, 0, 0, 0, 1, 0x14, 2, 0, ..] => "lnk",
        [0, 0, 0x27, 0x0a, ..] => "shp",
        [b'd', b'1'..=b'9', ..] if memchr::memmem::find(head, b"4:infod").is_some() => "torrent",
        // A signed profile's list, or a certificate as it is.
        [0x30, 0x82, ..] if memchr::memmem::find(head, b"<plist").is_some() => "plist",
        [0x30, 0x82, high, low, 0x30, ..]
            if usize::from(*high) << 8 | usize::from(*low) == head.len() - 4 =>
        {
            "cer"
        }
        _ if b.get(60, 8) == Some(b"BOOKMOBI") => "mobi",
        _ => return None,
    };
    // A part of one is none of these.
    (b.len() == head.len() as u64).then(|| crate::flow::flow(head, extension))
}

/// What a file unpacked from another is; one packed twice is not gone into.
pub(crate) fn unpacked(b: &Ends) -> Flow {
    READERS
        .iter()
        .find_map(|read| read(b))
        .and_then(Result::ok)
        .unwrap_or_else(|| crate::raw::flow(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_under_another_name_is_drawn_as_what_it_is() {
        let list = b"bplist00\xd1\x01\x02SAdaSBir\x08\x0b\x0f\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x13";
        let t = seen(list, list.len() as u64).bounded().text();
        assert!(t.contains("Ada") && t.contains("Bir"), "{t}");
        // Only its two ends came: what is there is shown.
        let part = seen(list, 1 << 30).bounded().text();
        assert!(part.contains("Its first bytes"), "{part}");
        // One that only starts as a font does.
        let t = seen(b"\0\x01\0\0\0\x09rest", 10).bounded().text();
        assert!(t.contains("Its first bytes"), "{t}");
    }
}
