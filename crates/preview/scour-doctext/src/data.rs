//! Files of numbers and records that say what they hold without all of it
//! being read: a Parquet table's columns, a MATLAB file's variables, a
//! recording of a network's traffic.

mod capture;
mod matlab;
mod parquet;

use scour_flow::Flow;

use crate::ends::Ends;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    let head = b.head();
    let read = match head.get(..4)? {
        b"PAR1" => parquet::read(b),
        b"MATL" if head.starts_with(b"MATLAB ") => matlab::read(b),
        [0xd4, 0xc3, 0xb2, 0xa1]
        | [0xa1, 0xb2, 0xc3, 0xd4]
        | [0x4d, 0x3c, 0xb2, 0xa1]
        | [0xa1, 0xb2, 0x3c, 0x4d] => capture::read(b),
        [0x0a, 0x0d, 0x0d, 0x0a] => capture::newer(b),
        _ => return None,
    };
    Some(read.ok_or_else(|| "it is cut short".into()))
}

#[cfg(test)]
mod tests;
