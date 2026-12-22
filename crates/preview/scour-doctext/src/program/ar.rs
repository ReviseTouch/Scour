//! A static library (`.a`, `.lib`, `.rlib`): the compiled parts it holds.

use scour_flow::{Align, Flow};

use super::{count, title};
use crate::build::Builder;
use crate::ends::Ends;
use crate::facts::{Facts, listed, said};

const MOST: usize = 100_000;

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    if !b.head().starts_with(b"!<arch>\n") {
        return Err("no static library".into());
    }
    let mut at = 8u64;
    let mut long: &[u8] = &[];
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut total = 0u64;
    let mut whole = true;
    while at < b.len() && rows.len() < MOST {
        let Some(h) = b.get(at, 60).filter(|h| h.ends_with(b"`\n")) else {
            whole = false;
            break;
        };
        let field = |a: usize, z: usize| String::from_utf8_lossy(&h[a..z]).trim().to_owned();
        let Ok(size) = field(48, 58).parse::<u64>() else {
            whole = false;
            break;
        };
        let body = at + 60;
        let name = field(0, 16);
        if name == "//" {
            long = b.get(body, size as usize).unwrap_or_default();
        } else if let Some((name, size)) = member(b, &name, long, body, size) {
            total += size;
            rows.push(vec![name, scour_extract::size(size)]);
        }
        at = body + size + (size & 1);
    }
    let mut out = Builder::default();
    title(
        &mut out,
        "",
        &said("Static library: compiled parts to link"),
    );
    let mut f = Facts::default();
    count(&mut f, "Parts", rows.len());
    f.put("Their size", scour_extract::size(total));
    if !whole {
        f.put("Read", said("only the start of it: it is large"));
    }
    f.draw(&mut out);
    listed(
        &mut out,
        &["Part", "Size"],
        vec![Align::Left, Align::Right],
        &rows,
    );
    Ok(out.finish())
}

/// A part's name and size, however it is written: GNU's long names in a
/// table, BSD's before the part itself. None for the table of what is where.
fn member(b: &Ends, name: &str, long: &[u8], body: u64, size: u64) -> Option<(String, u64)> {
    let (name, size) = if let Some(n) = name.strip_prefix("#1/") {
        let n: u64 = n.parse().ok()?;
        (b.text(body, n as usize)?, size.saturating_sub(n))
    } else if let Some(n) = name.strip_prefix('/').and_then(|n| n.parse::<usize>().ok()) {
        let rest = long.get(n..)?;
        let end = rest
            .iter()
            .position(|&c| c == b'\n' || c == 0)
            .unwrap_or(rest.len());
        let name = String::from_utf8_lossy(&rest[..end]);
        (name.trim_end_matches('/').to_owned(), size)
    } else {
        (name.trim_end_matches('/').to_owned(), size)
    };
    let index = name.is_empty()
        || name.starts_with("/SYM64")
        || name.starts_with("__.SYMDEF")
        || name.starts_with("/<");
    (!index).then_some((name, size))
}
