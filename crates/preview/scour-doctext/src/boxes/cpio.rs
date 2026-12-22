//! A CPIO archive, as a Linux machine starts from: files one after another,
//! listed as far as the file is here.

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::{Facts, said};
use crate::program::count;

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let head = b.head();
    let mut rows = Vec::new();
    let mut at = 0usize;
    while rows.len() < super::MOST {
        let Some(entry) = head.get(at..at + 110) else {
            break;
        };
        // Numbers of eight letters each, after the six of its name.
        let number = |n: usize| {
            let text = std::str::from_utf8(&entry[6 + n * 8..14 + n * 8]).ok()?;
            usize::from_str_radix(text, 16).ok()
        };
        if !entry.starts_with(b"07070") {
            break;
        }
        let (mode, size, name) = (number(1)?, number(6)?, number(11)?);
        let Some(name) = head.get(at + 110..at + 110 + name.saturating_sub(1)) else {
            break;
        };
        if name == b"TRAILER!!!" {
            break;
        }
        at = (at + 111 + name.len()).next_multiple_of(4) + size.next_multiple_of(4);
        // A folder is what is in it.
        if mode & 0o170_000 != 0o040_000 {
            let name = String::from_utf8_lossy(name).into_owned();
            rows.push(vec![name, scour_extract::size(size as u64)]);
        }
    }
    let mut out = Builder::default();
    out.say_caption(&said("CPIO archive"));
    let mut f = Facts::default();
    count(&mut f, "Files", rows.len());
    f.draw(&mut out);
    super::files(&mut out, &rows);
    Some(out.finish())
}
