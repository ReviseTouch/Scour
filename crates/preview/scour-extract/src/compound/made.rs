//! A compound file written for a test, here and in `scour-doctext`.

/// A compound file of 512-byte sectors holding `streams`, all of them in
/// the root; the short ones in the small sectors.
pub fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let end = 0xffff_fffeu32;
    let (mut smalls, mut small_next) = (Vec::new(), Vec::new());
    let mut sectors: Vec<u8> = Vec::new();
    let mut next: Vec<u32> = Vec::new();
    let put = |data: &[u8], sectors: &mut Vec<u8>, next: &mut Vec<u32>| -> u32 {
        if data.is_empty() {
            return end;
        }
        let first = next.len() as u32;
        let n = data.len().div_ceil(512) as u32;
        sectors.extend(data);
        sectors.resize((first + n) as usize * 512, 0);
        next.extend((1..n).map(|k| first + k));
        next.push(end);
        first
    };
    let mut entries = Vec::new();
    for (name, data) in streams {
        let first = if data.len() >= 4096 {
            put(data, &mut sectors, &mut next)
        } else {
            let first = small_next.len() as u32;
            let n = data.len().div_ceil(64) as u32;
            smalls.extend(*data);
            smalls.resize((first + n) as usize * 64, 0u8);
            small_next.extend((1..n).map(|k| first + k));
            if n > 0 {
                small_next.push(end);
            }
            first
        };
        entries.push((*name, 2u8, first, data.len()));
    }
    let small_table: Vec<u8> = small_next
        .iter()
        .flat_map(|n: &u32| n.to_le_bytes())
        .collect();
    let small_at = put(&small_table, &mut sectors, &mut next);
    let small_first = put(&smalls, &mut sectors, &mut next);
    entries.insert(0, ("Root Entry", 5, small_first, smalls.len()));
    let mut directory = Vec::new();
    for (name, kind, first, size) in entries {
        let mut e = [0u8; 128];
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        e[..units.len()].copy_from_slice(&units);
        e[64..66].copy_from_slice(&(units.len() as u16 + 2).to_le_bytes());
        e[66] = kind;
        e[116..120].copy_from_slice(&first.to_le_bytes());
        e[120..124].copy_from_slice(&(size as u32).to_le_bytes());
        directory.extend(e);
    }
    let directory_at = put(&directory, &mut sectors, &mut next);
    let tables = (next.len() + 1).div_ceil(127);
    let table_at = next.len() as u32;
    next.extend(vec![0xffff_fffd; tables]);
    next.resize(tables * 128, u32::MAX);
    let mut head = vec![0u8; 512];
    head[..8].copy_from_slice(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
    head[30] = 9;
    head[32] = 6;
    for (at, n) in [
        (44, tables as u32),
        (48, directory_at),
        (56, 4096),
        (60, small_at),
        (68, end),
    ] {
        head[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    head[76..].fill(0xff);
    for n in 0..tables as u32 {
        let at = 76 + n as usize * 4;
        head[at..at + 4].copy_from_slice(&(table_at + n).to_le_bytes());
    }
    head.extend(sectors);
    head.extend(next.iter().flat_map(|n| n.to_le_bytes()));
    head
}

/// A summary with one property.
pub fn summary(id: u32, kind: u32, value: &[u8]) -> Vec<u8> {
    let mut set = vec![0xfe, 0xff, 0, 0];
    set.resize(24, 0);
    set.extend(1u32.to_le_bytes());
    // Which set it is: SummaryInformation's own number.
    set.extend([
        0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3,
        0xd9,
    ]);
    set.extend(48u32.to_le_bytes());
    for n in [24 + value.len() as u32, 1, id, 16, kind] {
        set.extend(n.to_le_bytes());
    }
    set.extend(value);
    set
}
