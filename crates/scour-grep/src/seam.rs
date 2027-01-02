//! Where a buffer is divided when more of the file is to be read.

use memchr::memrchr;

use crate::excerpt::Kind;

/// After the last line of `hay` when that is in its last `keep` bytes, so no
/// line is searched in two halves; otherwise `keep` from the end. A UTF-16
/// file is never divided inside a character's two bytes.
pub(crate) fn seam(hay: &[u8], kind: Kind, keep: usize) -> usize {
    let floor = hay.len().saturating_sub(keep);
    match kind {
        Kind::Text => match memrchr(b'\n', hay) {
            Some(i) if i + 1 >= floor => i + 1,
            _ => floor,
        },
        Kind::Wide(big) => {
            let floor = floor & !1;
            let ends = if big { [0, b'\n'] } else { [b'\n', 0] };
            let tail = hay[floor..].as_chunks::<2>().0;
            tail.iter()
                .rposition(|unit| *unit == ends)
                .map_or(floor, |i| floor + (i + 1) * 2)
        }
        Kind::Binary => floor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_is_divided_after_a_line_or_a_whole_character() {
        assert_eq!(seam(b"one\ntwo\nthr", Kind::Text, 6), 8);
        assert_eq!(seam(b"one\ntwothree", Kind::Text, 4), 8);
        let le = b"a\0\n\0b\0c\0";
        assert_eq!(seam(le, Kind::Wide(false), 6), 4);
        assert_eq!(seam(le, Kind::Wide(false), 3), 4);
        assert_eq!(seam(b"\0a\0\n\0b", Kind::Wide(true), 4), 4);
        assert_eq!(seam(b"a\n\0\n", Kind::Binary, 1), 3);
    }
}
