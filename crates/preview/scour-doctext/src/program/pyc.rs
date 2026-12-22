//! A compiled Python file (`.pyc`): the Python that made it, when, and what
//! can be read in it.

use scour_flow::Flow;

use super::title;
use crate::build::Builder;
use crate::ends::{Ends, Order::Little};
use crate::facts::{Facts, said, utc};

/// The first number each Python 3 wrote, and which it was.
const PYTHONS: &[(u16, &str)] = &[
    (3000, "3.0"),
    (3141, "3.1"),
    (3160, "3.2"),
    (3190, "3.3"),
    (3250, "3.4"),
    (3320, "3.5"),
    (3360, "3.6"),
    (3390, "3.7"),
    (3400, "3.8"),
    (3420, "3.9"),
    (3430, "3.10"),
    (3450, "3.11"),
    (3500, "3.12"),
    (3550, "3.13"),
    (3600, "3.14"),
    (3650, "3.15"),
];

pub(super) fn version(b: &Ends) -> Option<&'static str> {
    let n = b.u16(0, Little)?;
    match n {
        62211 => Some("2.7"),
        3000..3700 => PYTHONS.iter().rev().find(|p| p.0 <= n).map(|p| p.1),
        _ => None,
    }
}

pub(super) fn flow(b: &Ends) -> Result<Flow, String> {
    let version = version(b).ok_or("no compiled Python")?;
    let mut out = Builder::default();
    title(&mut out, "", &said("Compiled Python code"));
    let mut f = Facts::default();
    f.put("Made by", format!("Python {version}"));
    // Since 3.7 a flag says whether a date or a hash of the source follows.
    if b.u16(0, Little).is_some_and(|n| (3390..3700).contains(&n)) && b.u32(4, Little) == Some(0) {
        f.put(
            "Source changed",
            b.u32(8, Little)
                .map(|t| utc(i64::from(t)))
                .unwrap_or_default(),
        );
        f.put(
            "Source size",
            b.u32(12, Little)
                .map(|n| scour_extract::size(u64::from(n)))
                .unwrap_or_default(),
        );
    }
    f.draw(&mut out);
    crate::raw::rest(b, &mut out);
    Ok(out.finish())
}
