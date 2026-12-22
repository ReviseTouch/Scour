//! A database of Access 2000's shape written by hand: its catalogue and one
//! table, a row of it deleted and one moved.

use super::pages::{HEADER, rc4};
use super::*;
use std::io::Write as _;

const PAGE: usize = 4096;

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A definition: columns by name, kind and, for those of a fixed length,
/// where they lie and how long they are; its map's row on page 1.
fn definition(columns: &[(&str, u8, Option<(u16, u16)>)], map: u8) -> Vec<u8> {
    let mut b = vec![0u8; PAGE];
    b[0] = 2;
    let varies = columns.iter().filter(|c| c.2.is_none()).count() as u16;
    put(&mut b, 0x2b, &varies.to_le_bytes());
    put(&mut b, 0x2d, &(columns.len() as u16).to_le_bytes());
    put(&mut b, 0x37, &[map, 1, 0, 0]);
    let (mut at, mut turn) = (0x3f, 0u16);
    for (n, (_, kind, fixed)) in columns.iter().enumerate() {
        b[at] = *kind;
        put(&mut b, at + 5, &(n as u16).to_le_bytes());
        put(&mut b, at + 7, &turn.to_le_bytes());
        match fixed {
            Some((place, len)) => {
                b[at + 15] = 1;
                put(&mut b, at + 21, &place.to_le_bytes());
                put(&mut b, at + 23, &len.to_le_bytes());
            }
            None => turn += 1,
        }
        at += 25;
    }
    for (name, ..) in columns {
        let name = wide(name);
        put(&mut b, at, &(name.len() as u16).to_le_bytes());
        put(&mut b, at + 2, &name);
        at += 2 + name.len();
    }
    b
}

/// A page of rows, each with the marks of its place: from the page's end down.
fn data(kind: u8, rows: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut b = vec![0u8; PAGE];
    b[0] = kind;
    put(&mut b, 12, &(rows.len() as u16).to_le_bytes());
    let mut end = PAGE;
    for (n, (marks, row)) in rows.iter().enumerate() {
        end -= row.len();
        put(&mut b, end, row);
        put(&mut b, 14 + n * 2, &(end as u16 | marks).to_le_bytes());
    }
    b
}

/// A row: its fixed bytes, its others, and which of its columns are set.
fn row(columns: u16, fixed: &[u8], others: &[Vec<u8>], set: u8) -> Vec<u8> {
    let mut b = columns.to_le_bytes().to_vec();
    b.extend(fixed);
    let mut places = vec![b.len() as u16];
    for o in others {
        b.extend(o);
        places.push(b.len() as u16);
    }
    for p in places.iter().rev() {
        b.extend(p.to_le_bytes());
    }
    b.extend((others.len() as u16).to_le_bytes());
    b.push(set);
    b
}

/// The map of the one page `n`.
fn map(n: u32) -> Vec<u8> {
    let mut b = vec![0u8; 69];
    put(&mut b, 1, &n.to_le_bytes());
    b[5] = 1;
    b
}

fn database_of(key: u32) -> Vec<u8> {
    let mut head = vec![0u8; PAGE];
    put(&mut head, 0, b"\0\x01\0\0Standard Jet DB\0\x01");
    put(&mut head, 0x3e, &key.to_le_bytes());
    rc4(HEADER, &mut head[0x18..0x98]);
    let object = |id: u32, flags: u32, name: &str| {
        let fixed = [
            &id.to_le_bytes()[..],
            &1u16.to_le_bytes(),
            &flags.to_le_bytes(),
        ]
        .concat();
        (0, row(4, &fixed, &[wide(name)], 0b1111))
    };
    let catalogue = [
        ("Id", 4, Some((0, 4))),
        ("Type", 3, Some((4, 2))),
        ("Flags", 4, Some((6, 4))),
        ("Name", 10, None),
    ];
    let people = [
        ("No", 4, Some((0, 4))),
        ("Ad", 10, None),
        ("Üye", 1, Some((4, 1))),
        ("Not", 12, None),
        ("Doğum", 8, Some((4, 8))),
    ];
    let person = |no: u32, name: &[u8], note: Vec<u8>, born: f64, set: u8| {
        let fixed = [&no.to_le_bytes()[..], &born.to_le_bytes()].concat();
        row(5, &fixed, &[name.to_vec(), note], set)
    };
    // A note in the row itself, and one in a row of its own on page 5.
    let mut here = (wide("kısa").len() as u32 | 0x8000_0000)
        .to_le_bytes()
        .to_vec();
    here.extend([0; 8]);
    here.extend(wide("kısa"));
    let mut there = (6u32 | 0x4000_0000).to_le_bytes().to_vec();
    there.extend([1, 7, 0, 0, 0, 0, 0, 0]);
    let mut pages = [
        head,
        data(1, &[(0, map(4)), (0, map(6))]),
        definition(&catalogue, 0),
        definition(&people, 1),
        data(
            1,
            &[
                object(2, 0x8000_0000, "MSysObjects"),
                object(3, 0, "Kişiler"),
            ],
        ),
        vec![0u8; PAGE],
        data(
            1,
            &[
                (0, person(1, b"\xff\xfeAda", here, 5_480.0, 0b11111)),
                (
                    0x8000,
                    person(2, b"\xff\xfeSilinen", Vec::new(), 0.0, 0b1111),
                ),
                (0x4000, vec![0, 7, 0, 0]),
            ],
        ),
        data(
            1,
            &[
                (0, person(3, &wide("Işık"), there, 45_000.5, 0b11011)),
                (0, wide("not")),
            ],
        ),
    ];
    if key != 0 {
        for (n, p) in pages.iter_mut().enumerate().skip(1) {
            rc4((key ^ n as u32).to_le_bytes(), p);
        }
    }
    pages.concat()
}

/// Each sheet's name, and its cells.
fn shown(b: &[u8]) -> Result<String, String> {
    let mut f = tempfile::tempfile().unwrap();
    f.write_all(b).unwrap();
    std::io::Seek::rewind(&mut f).unwrap();
    let flow = database(f)?;
    let names = flow.blocks.iter().map(|b| match b {
        Block::Sheet(s) => format!("[{}]", s.name),
        _ => String::new(),
    });
    Ok(names.collect::<String>() + &flow.text())
}

#[test]
fn a_table_is_a_sheet_of_its_rows() {
    let t = shown(&database_of(0)).unwrap();
    assert!(t.starts_with("[Kişiler]") && !t.contains("MSys"), "{t}");
    for cell in [
        "No",
        "Üye",
        "Doğum",
        "Ada",
        "kısa",
        "1915-01-01",
        "Işık",
        "not",
        "2023-03-15 12:00",
    ] {
        assert!(t.contains(cell), "{cell}: {t}");
    }
    assert!(!t.contains("Silinen"), "a deleted row is left: {t}");
    assert_eq!(t.matches('✓').count(), 1, "{t}");
}

#[test]
fn an_encoded_one_is_read_and_a_broken_one_refused() {
    let b = database_of(0x1234_5678);
    assert!(shown(&b).unwrap().contains("Işık"));
    // The catalogue's page as a password leaves it: not one that reads.
    let mut locked = b.clone();
    locked[2 * PAGE..3 * PAGE].fill(0x5a);
    assert!(shown(&locked).unwrap_err().contains("password"));
    assert!(shown(&b[..300]).is_err());
    assert!(shown(b"\0\x01\0\0not one").is_err());
}
