//! A colour profile (`.icc`, `.icm`): what it is for, and the colours it
//! measures its own by.

use scour_flow::Flow;

use crate::build::Builder;
use crate::ends::{Ends, Order::Big};
use crate::facts::{Facts, said};
use crate::program::title;

pub(crate) fn flow(b: &Ends) -> Option<Result<Flow, String>> {
    if b.get(36, 4)? != b"acsp" {
        return None;
    }
    Some(read(b).ok_or_else(|| "its tags are cut short".into()))
}

fn read(b: &Ends) -> Option<Flow> {
    let code = |at: u64| {
        b.get(at, 4)
            .map(|c| String::from_utf8_lossy(c).trim().to_owned())
    };
    let tag = |name: &[u8; 4]| {
        (0..u64::from(b.u32(128, Big)?).min(200)).find_map(|n| {
            let at = 132 + n * 12;
            (b.get(at, 4)? == name)
                .then(|| Some((u64::from(b.u32(at + 4, Big)?), b.u32(at + 8, Big)? as usize)))?
        })
    };
    let text = |name: &[u8; 4]| tag(name).and_then(|(at, len)| words(b.get(at, len)?));
    let mut out = Builder::default();
    title(
        &mut out,
        &text(b"desc").unwrap_or_default(),
        &said("Colour profile"),
    );
    let mut f = Facts::default();
    f.put(
        "For",
        match b.get(12, 4)? {
            b"scnr" => said("Scanner or camera"),
            b"mntr" => said("Screen"),
            b"prtr" => said("Printer"),
            b"link" => said("From one device to another"),
            b"spac" => said("Colour space"),
            b"abst" => said("An effect"),
            _ => said("Named colours"),
        },
    );
    f.put("Colours", code(16)?);
    f.put("Measured in", code(20)?);
    let version = b.get(8, 2)?;
    f.put("Version", format!("{}.{}", version[0], version[1] >> 4));
    let date: Vec<u16> = (0..5).map_while(|n| b.u16(24 + n * 2, Big)).collect();
    if let [year @ 1980..=2200, month, day, hour, minute] = date[..] {
        f.put(
            "Created",
            format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}"),
        );
    }
    f.put("Made by", text(b"dmnd").unwrap_or_default());
    f.put("Device", text(b"dmdd").unwrap_or_default());
    f.put("Rights", text(b"cprt").unwrap_or_default());
    f.draw(&mut out);
    Some(out.finish())
}

/// A tag's words, in any of the three ways it may have them.
fn words(b: &[u8]) -> Option<String> {
    let word = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let text = match b.get(..4)? {
        b"text" => String::from_utf8_lossy(b.get(8..)?).into_owned(),
        b"desc" => String::from_utf8_lossy(b.get(12..12usize.checked_add(word(8)?)?)?).into_owned(),
        b"mluc" => {
            let (len, at) = (word(20)?, word(24)?);
            let units = b.get(at..at.checked_add(len)?)?.as_chunks::<2>().0;
            let units: Vec<u16> = units.iter().map(|x| u16::from_be_bytes(*x)).collect();
            String::from_utf16_lossy(&units)
        }
        _ => return None,
    };
    Some(text.trim_matches(['\0', ' ']).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_says_what_it_is_for() {
        let mut b = vec![0u8; 128];
        b[8..10].copy_from_slice(&[4, 0x30]);
        b[12..24].copy_from_slice(b"mntrRGB XYZ ");
        b[24..34].copy_from_slice(&[7, 0xea, 0, 12, 0, 22, 0, 9, 0, 5]);
        b[36..40].copy_from_slice(b"acsp");
        let name: Vec<u8> = "Ekran P3"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        b.extend([0, 0, 0, 1]);
        b.extend(b"desc");
        b.extend([0, 0, 0, 144, 0, 0, 0, 28 + name.len() as u8]);
        b.extend(b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0ctrTR\0\0\0");
        b.push(name.len() as u8);
        b.extend([0, 0, 0, 28]);
        b.extend(name);
        let t = flow(&Ends::whole(&b)).unwrap().unwrap().bounded().text();
        assert!(
            t.starts_with("Ekran P3\nColour profile\nFor\nScreen\nColours\nRGB\n"),
            "{t}"
        );
        assert!(t.contains("4.3") && t.contains("2026-12-22 09:05"), "{t}");
    }
}
