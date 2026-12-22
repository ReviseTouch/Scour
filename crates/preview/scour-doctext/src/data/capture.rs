//! What a network carried, recorded (`.pcap`, `.pcapng`): how many packets,
//! over how long, and by what. Their contents are not shown.

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::{Ends, Order};
use crate::facts::{Facts, said};
use crate::program::count;

fn link(n: u32) -> &'static str {
    match n {
        0 | 108 => "Loopback",
        1 => "Ethernet",
        101 | 228 | 229 => "IP",
        105 | 127 => "Wi-Fi",
        113 | 276 => "Linux",
        189 | 220 | 249 => "USB",
        187 | 201 | 251 => "Bluetooth",
        _ => "",
    }
}

fn drawn(f: &Facts) -> Flow {
    let mut out = Builder::default();
    out.say_caption(&said("Recorded network traffic"));
    f.draw(&mut out);
    out.finish()
}

pub(super) fn read(b: &Ends) -> Option<Flow> {
    let order = match b.head() {
        [0xa1, ..] => Order::Big,
        _ => Order::Little,
    };
    let (mut at, mut packets, mut bytes) = (24, 0, 0u64);
    let (mut first, mut last) = (0, 0);
    while let (Some(when), Some(here), Some(whole)) = (
        b.u32(at, order),
        b.u32(at + 8, order),
        b.u32(at + 12, order),
    ) {
        // Only where a large file's start ends does the count stop short.
        if at >= b.head().len() as u64 {
            break;
        }
        if packets == 0 {
            first = when;
        }
        last = when;
        packets += 1;
        bytes += u64::from(whole);
        at += 16 + u64::from(here);
    }
    let mut f = Facts::default();
    f.put("Recorded on", link(b.u32(20, order)? & 0xffff));
    f.put("Started", crate::when(i64::from(first)));
    if b.len() == b.head().len() as u64 {
        f.put("Ended", crate::when(i64::from(last)));
        count(&mut f, "Packets", packets);
        f.put("Size", scour_extract::size(bytes));
    }
    Some(drawn(&f))
}

/// The newer kind: blocks, each with its length, the first with who wrote it.
pub(super) fn newer(b: &Ends) -> Option<Flow> {
    let order = match b.get(8, 4)? {
        [0x4d, 0x3c, 0x2b, 0x1a] => Order::Little,
        [0x1a, 0x2b, 0x3c, 0x4d] => Order::Big,
        _ => return None,
    };
    let mut f = Facts::default();
    // Its notes: a number, a length, then that much text.
    let end = u64::from(b.u32(4, order)?).saturating_sub(4);
    let mut at = 24;
    while at + 4 <= end {
        let (kind, len) = (b.u16(at, order)?, b.u16(at + 2, order)?);
        let text = || {
            let bytes = b.get(at + 4, usize::from(len))?;
            Some(String::from_utf8_lossy(bytes).into_owned())
        };
        match kind {
            0 => break,
            3 => f.put("System", text()?),
            4 => f.put("Made with", text()?),
            _ => {}
        }
        at += 4 + u64::from(len).next_multiple_of(4);
    }
    let (mut at, mut packets) = (0, 0);
    while let (Some(kind), Some(len)) = (b.u32(at, order), b.u32(at + 4, order)) {
        if len < 12 || at >= b.head().len() as u64 {
            break;
        }
        match kind {
            1 if packets == 0 => f.put("Recorded on", link(u32::from(b.u16(at + 8, order)?))),
            3 | 6 => packets += 1,
            _ => {}
        }
        at += u64::from(len);
    }
    if b.len() == b.head().len() as u64 {
        count(&mut f, "Packets", packets);
    }
    Some(drawn(&f))
}
