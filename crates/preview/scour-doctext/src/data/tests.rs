//! One of each, written by hand.

use super::*;

fn shown(b: &[u8]) -> String {
    flow(&Ends::whole(b)).unwrap().unwrap().bounded().text()
}

#[test]
fn a_parquet_table_names_its_columns() {
    // The table, a step of one column, and a column of its own.
    let named = |name: &str| [&[0x18, name.len() as u8], name.as_bytes()].concat();
    let end = [
        &[0x15, 2, 0x19, 0x4c][..],
        &[0x48][..],
        &named("t")[1..],
        &[0x15, 4, 0],
        &[0x48],
        &named("kisi")[1..],
        &[0x15, 2, 0],
        &[0x15, 12, 0x38],
        &named("ad")[1..],
        &[0x25, 0, 0],
        &[0x15, 4, 0x38],
        &named("yas")[1..],
        &[0],
        // Rows, no groups, and who wrote it.
        &[0x16, 0xd0, 0x0f, 0x19, 0x0c, 0x28],
        &named("bir yazar")[1..],
        &[0],
    ]
    .concat();
    let b = [
        b"PAR1",
        &end[..],
        &(end.len() as u32).to_le_bytes(),
        b"PAR1",
    ]
    .concat();
    let t = shown(&b);
    assert!(
        t.contains("Rows\n1,000\nColumns\n2\nMade with\nbir yazar"),
        "{t}"
    );
    assert!(t.contains("kisi.ad\ntext\nyas\nint64"), "{t}");
    assert!(flow(&Ends::whole(&b[..20])).unwrap().is_err());
}

#[test]
fn matlabs_variables_are_listed() {
    let line = "MATLAB 5.0 MAT-file, Platform: MACI64, Created on: Tue Dec 22 2026";
    let mut b = format!("{line:<124}").into_bytes();
    b.extend([0, 1, b'I', b'M']);
    let words = |v: &[u32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let variable = [
        words(&[6, 8, 6, 0, 5, 8, 3, 4, 2 << 16 | 1]),
        b"xy\0\0".to_vec(),
    ]
    .concat();
    b.extend(words(&[14, variable.len() as u32]));
    b.extend(&variable);
    let t = shown(&b);
    assert!(
        t.contains("Made with\nMACI64\nCreated\nTue Dec 22 2026\nVariables\n1"),
        "{t}"
    );
    assert!(t.contains("xy\n3 × 4\ndouble"), "{t}");
}

#[test]
fn a_recording_counts_its_packets() {
    let words = |v: &[u32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let mut b = words(&[0xa1b2_c3d4, 0x0004_0002, 0, 0, 65535, 1]);
    for second in [1_766_394_000, 1_766_394_060] {
        b.extend(words(&[second, 0, 4, 1500, 7]));
    }
    let t = shown(&b);
    assert!(
        t.contains("Recorded on\nEthernet") && t.contains("Packets\n2\nSize\n3 KB"),
        "{t}"
    );

    let mut b = words(&[0x0a0d_0d0a, 40, 0x1a2b_3c4d, 1, 0, 0]);
    b.extend([4, 0, 5, 0]);
    b.extend(b"tshar\0\0\0");
    b.extend(words(&[40]));
    b.extend(words(&[6, 12, 12, 6, 12, 12]));
    let t = shown(&b);
    assert!(t.contains("Made with\ntshar\nPackets\n2"), "{t}");
}
