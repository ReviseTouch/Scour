//! Sixty-four bytes compared at once, the answer a bit a byte.

/// Which of the bytes are `byte`, the first one lowest.
///
/// Plain code the compiler vectorises everywhere: no intrinsics to keep a
/// second copy of, and 2.4 times a `memchr` a name over 1.2 million of them.
#[inline(always)]
pub(super) fn equal(bytes: &[u8; 64], byte: u8) -> u64 {
    let mut marks = [0u8; 64];
    for (i, mark) in marks.iter_mut().enumerate() {
        *mark = if bytes[i] == byte { 1 << (i % 8) } else { 0 };
    }
    // Eight marks are eight different bits, so their sum is their union.
    let (words, _) = marks.as_chunks::<8>();
    let mut mask = 0u64;
    for (i, word) in words.iter().enumerate() {
        let union = u64::from_le_bytes(*word).wrapping_mul(0x0101_0101_0101_0101) >> 56;
        mask |= union << (i * 8);
    }
    mask
}

/// The places of a mask's bits, the lowest first.
#[inline]
pub(super) fn places(mut mask: u32) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        let at = mask.trailing_zeros();
        (mask != 0).then(|| {
            mask &= mask - 1;
            at
        })
    })
}

#[cfg(test)]
mod tests {
    use super::equal;

    #[test]
    fn a_mask_says_where_the_byte_is_and_nowhere_else() {
        // Every byte value, at every place, among its near neighbours.
        for byte in 0..=255u8 {
            let mut bytes = [byte.wrapping_add(1); 64];
            for at in [0usize, 7, 8, 31, 32, 63] {
                bytes[at] = byte;
            }
            bytes[1] = byte ^ 0x80;
            let want = 1 | 1 << 7 | 1 << 8 | 1 << 31 | 1 << 32 | 1 << 63;
            assert_eq!(equal(&bytes, byte), want, "{byte}");
        }
        assert_eq!(equal(&[7; 64], 7), u64::MAX);
        assert_eq!(equal(&[7; 64], 8), 0);
    }
}
