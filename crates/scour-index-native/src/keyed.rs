//! Rows put in the order of a string each has, ties in row order.
//!
//! The strings lie all over an arena, and sorting by comparison reads two of
//! them a step. Eight bytes of each are read once instead and sorted as a
//! number with the row behind it; the rows those leave equal read their next
//! eight.

/// Fewer rows are sorted without the buckets, which cost their own number.
const BUCKETED: usize = 8_192;

/// The rows `0..rows` by their keys, and a bit per position that begins a key
/// unlike the one before. No key holds a nought byte. `order` is only reused.
pub(crate) fn order<'k>(
    rows: usize,
    mut order: Vec<u32>,
    key: impl Fn(u32) -> &'k [u8],
) -> (Vec<u32>, Vec<u8>) {
    let mut groups = vec![0u8; rows.div_ceil(8)];
    let mut begins = |i: usize| groups[i / 8] |= 1 << (i % 8);
    let mut held = Vec::new();
    order.clear();
    if rows < BUCKETED {
        order.extend(0..rows as u32);
        sort(&mut order, &key, 0, &mut held, &mut begins);
        return (order, groups);
    }
    // By the first two bytes, so what is held beside the rows is one bucket's.
    let bucket = |row: u32| (eight(key(row), 0) >> 48) as usize;
    let mut ends = vec![0u32; 1 << 16];
    (0..rows as u32).for_each(|row| ends[bucket(row)] += 1);
    let mut before = 0;
    for end in &mut ends {
        before += std::mem::replace(end, before);
    }
    order.resize(rows, 0);
    for row in 0..rows as u32 {
        let next = &mut ends[bucket(row)];
        order[*next as usize] = row;
        *next += 1;
    }
    let mut start = 0;
    for (first, end) in ends.into_iter().enumerate() {
        let end = end as usize;
        // A key of fewer than two bytes is all in its bucket's number.
        if start < end && first & 0xff == 0 {
            begins(start);
        } else {
            let mut begins = |i: usize| begins(start + i);
            sort(&mut order[start..end], &key, 2, &mut held, &mut begins);
        }
        start = end;
    }
    (order, groups)
}

/// Put climbing `rows` in the order of what their keys hold from byte `from` on,
/// telling `begins` each position where one unlike the last begins. `held` is
/// room for the numbers, given back as it came.
pub(crate) fn sort<'k>(
    rows: &mut [u32],
    key: &impl Fn(u32) -> &'k [u8],
    from: usize,
    held: &mut Vec<u128>,
    begins: &mut dyn FnMut(usize),
) {
    let mut end = rows.len();
    if end <= 1 {
        return if end == 1 {
            begins(0)
        };
    }
    let base = held.len();
    held.extend(
        rows.iter()
            .map(|&row| u128::from(eight(key(row), from)) << 32 | u128::from(row)),
    );
    held[base..].sort_unstable();
    for (slot, &one) in rows.iter_mut().zip(&held[base..]) {
        *slot = one as u32;
    }
    // The equal ones, from the last back: each gives its room to its own sort.
    while end > 0 {
        let value = (held[base + end - 1] >> 32) as u64;
        let same = |&one: &u128| (one >> 32) as u64 == value;
        let start = held[base..].iter().rposition(|one| !same(one));
        let start = start.map_or(0, |last| last + 1);
        held.truncate(base + start);
        if value & 0xff == 0 {
            // They ended within these eight bytes: one key, its rows climbing.
            begins(start);
        } else {
            let mut begins = |i: usize| begins(start + i);
            sort(&mut rows[start..end], key, from + 8, held, &mut begins);
        }
        end = start;
    }
}

/// Eight bytes of a key from `from` on, the first the highest, noughts past its
/// end: a key that ends there comes before any that goes on.
fn eight(key: &[u8], from: usize) -> u64 {
    let rest = key.get(from..).unwrap_or_default();
    u64::from_be_bytes(rest.first_chunk().copied().unwrap_or_else(|| {
        let mut eight = [0; 8];
        eight[..rest.len()].copy_from_slice(rest);
        eight
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order and its groups are what comparing the strings gives, over few
    /// and many rows, short strings and ones alike for longer than a number.
    #[test]
    fn rows_come_out_as_their_strings_compare() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % below
        };
        for rows in [0, 1, 2, 31, 700, BUCKETED + 1_234] {
            let keys: Vec<Vec<u8>> = (0..rows)
                .map(|_| {
                    let mut key = b"node_modules/"[..next(14)].to_vec();
                    let tail = [0, 1, 3, 8, 21][next(5)];
                    key.extend((0..tail).map(|_| b"ab.\xc3\xff\x01"[next(6)]));
                    key
                })
                .collect();
            let (got, groups) = order(rows, vec![7; 3], |row| &keys[row as usize]);
            let mut want: Vec<u32> = (0..rows as u32).collect();
            want.sort_by_key(|&row| (&keys[row as usize], row));
            assert_eq!(got, want, "{rows} rows");
            for i in 0..rows {
                let begins = i == 0 || keys[want[i] as usize] != keys[want[i - 1] as usize];
                assert_eq!(
                    groups[i / 8] >> (i % 8) & 1 != 0,
                    begins,
                    "{rows} rows, at {i}"
                );
            }
        }
    }
}
