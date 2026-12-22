//! A program's translations as it reads them (`.mo`): each text and what it
//! is in the other language.

use scour_flow::{Align, Flow};

use crate::build::Builder;
use crate::ends::{Ends, Order};
use crate::facts::{Facts, listed, said};
use crate::program::{count, title};

const MOST: u32 = 20_000;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let order = match b.head().get(..4)? {
        [0xde, 0x12, 0x04, 0x95] => Order::Little,
        [0x95, 0x04, 0x12, 0xde] => Order::Big,
        _ => return None,
    };
    Some(read(b, order).ok_or_else(|| "its tables are cut short".into()))
}

fn read(b: &Ends, order: Order) -> Option<Flow> {
    let total = b.u32(8, order)?;
    let tables = (b.u32(12, order)?, b.u32(16, order)?);
    let text = |table: u32, n: u32| {
        let at = u64::from(table) + u64::from(n) * 8;
        let (len, from) = (b.u32(at, order)?, b.u32(at + 4, order)?);
        let bytes = b.get(u64::from(from), len.min(4096) as usize)?;
        // Before a mark, where it is said; after a zero, its plural.
        let bytes = bytes.rsplit(|&c| c == 4).next()?;
        Some(String::from_utf8_lossy(bytes).replace('\0', "\n"))
    };
    let mut rows = Vec::new();
    let mut head = String::new();
    for n in 0..total.min(MOST) {
        let (from, to) = (text(tables.0, n)?, text(tables.1, n)?);
        if from.is_empty() {
            head = to;
        } else {
            rows.push(vec![from, to]);
        }
    }
    let of = |name: &str| {
        head.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .map(|v| v.trim().to_owned())
            .unwrap_or_default()
    };
    let mut out = Builder::default();
    // The name a new catalogue has until somebody gives it one.
    let name = of("Project-Id-Version");
    let name = if name.starts_with("PACKAGE") {
        ""
    } else {
        &name
    };
    title(&mut out, name, &said("Translation catalogue"));
    let mut f = Facts::default();
    f.put("Language", of("Language"));
    f.put("Changed", of("PO-Revision-Date"));
    f.put("Changed by", of("Last-Translator"));
    count(&mut f, "Texts", total as usize);
    f.draw(&mut out);
    out.part("Texts");
    listed(
        &mut out,
        &["Text", "Translation"],
        vec![Align::Left, Align::Left],
        &rows,
    );
    Some(out.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_text_stands_by_its_translation() {
        let pairs = [
            ("", "Language: tr\nLast-Translator: Biri\n"),
            ("menu\u{4}Open", "Aç"),
            ("{} file\0{} files", "{} dosya"),
        ];
        let start = 28 + pairs.len() * 16;
        let (mut head, mut text) = (Vec::new(), Vec::new());
        for which in [0, 1] {
            for p in pairs {
                let s = if which == 0 { p.0 } else { p.1 };
                head.extend((s.len() as u32).to_le_bytes());
                head.extend(((start + text.len()) as u32).to_le_bytes());
                text.extend(s.as_bytes());
                text.push(0);
            }
        }
        let mut b = vec![
            0xde, 0x12, 0x04, 0x95, 0, 0, 0, 0, 3, 0, 0, 0, 28, 0, 0, 0, 52, 0, 0, 0,
        ];
        b.resize(28, 0);
        b.extend(head);
        b.extend(text);
        let t = flow(&Ends::whole(&b)).unwrap().unwrap().bounded().text();
        assert!(
            t.contains("Language\ntr\n") && t.contains("Changed by\nBiri"),
            "{t}"
        );
        assert!(t.contains("Open\nAç\n{} file\n{} files\n{} dosya"), "{t}");
        assert!(flow(&Ends::whole(&b[..60])).unwrap().is_err());
    }
}
