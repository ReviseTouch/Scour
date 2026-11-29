//! Text as tags store it. What a tag calls Latin-1 was mostly written by
//! Windows programs in the machine's code page, so it is read as UTF-8 when it
//! is that, and otherwise as Latin-1 with Windows' punctuation; Turkish that
//! went through Latin-1 on its way in is mended where it is found ([`mend`]).

use std::borrow::Cow;

const U: char = '\u{FFFD}';

/// 0x80–0x9F of Windows-1252 and 1254, as `scour-extract` reads them.
const C1: [char; 32] = [
    '€', U, '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', U, U, U, //
    U, '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', U, U, 'Ÿ',
];

fn latin(b: u8) -> char {
    match b {
        0x80..=0x9F => C1[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// Bytes a tag says are Latin-1, or says nothing about.
pub(crate) fn single(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => b.iter().map(|&x| latin(x)).collect(),
    }
}

/// UTF-16 in the order its mark says, little-endian without one. A mark
/// counts only where a string starts; elsewhere 0xFFFE is a widened byte.
pub(crate) fn utf16(b: &[u8], big: bool) -> String {
    let (mut big, mut start) = (big, true);
    let mut units = Vec::with_capacity(b.len() / 2);
    for &pair in b.as_chunks::<2>().0 {
        let u = if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        };
        match u {
            0xFEFF => {}
            0xFFFE if start => big = !big,
            _ => units.push(u),
        }
        start = u == 0;
    }
    // Some writers widened a code page's bytes as signed: 0xFE became 0xFFFE.
    let widened =
        units.iter().any(|&u| u >= 0xFF80) && units.iter().all(|&u| !(0x100..0xFF80).contains(&u));
    if widened {
        return units.iter().map(|&u| latin(u as u8)).collect();
    }
    String::from_utf16_lossy(&units)
}

/// Turkish read as Latin-1 on its way into a tag — `DEÐÝL` for `DEĞİL` —
/// mended, unless the text has a letter Turkish never writes: Icelandic's
/// `Guðmundsdóttir` and Czech's `Nový čas` stay as they are.
pub(crate) fn mend(s: &str) -> Cow<'_, str> {
    if let Some(once) = utf8_twice(s) {
        return Cow::Owned(once);
    }
    let suspect = s
        .chars()
        .any(|c| matches!(c, 'Ð' | 'Ý' | 'Þ' | 'ð' | 'ý' | 'þ'));
    let foreign = |c: char| {
        matches!(
            c,
            'á' | 'é' | 'í' | 'ó' | 'ú' | 'æ' | 'Á' | 'É' | 'Í' | 'Ó' | 'Ú' | 'Æ'
        ) || (u32::from(c) > 0xFF
            && c.is_alphabetic()
            && !matches!(c, 'Ğ' | 'ğ' | 'İ' | 'ı' | 'Ş' | 'ş'))
    };
    if !suspect || s.chars().any(foreign) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .map(|c| match c {
                'Ð' => 'Ğ',
                'Ý' => 'İ',
                'Þ' => 'Ş',
                'ð' => 'ğ',
                'ý' => 'ı',
                'þ' => 'ş',
                _ => c,
            })
            .collect(),
    )
}

/// ID3's four encodings: 0 Latin-1, 1 UTF-16 with a mark, 2 UTF-16BE, 3 UTF-8.
pub(crate) fn id3(encoding: u8, b: &[u8]) -> String {
    match encoding {
        1 => utf16(b, b.starts_with(&[0xFE, 0xFF])),
        2 => utf16(b, true),
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => single(b),
    }
}

/// Several values in one field, as ID3 2.4 and Vorbis comments allow, joined.
pub(crate) fn values(s: &str) -> String {
    s.split('\0')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A genre as ID3 writes it — `Rock`, `17`, `(17)`, `(17)Rock` — by name.
pub(crate) fn genre(s: &str) -> String {
    let s = s.trim();
    let (number, rest) = match s.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((n, rest)) => (n, rest.trim()),
        None => (s, ""),
    };
    if !rest.is_empty() {
        return rest.to_owned();
    }
    match number.parse::<usize>().ok().and_then(|n| GENRES.get(n)) {
        Some(name) => (*name).to_owned(),
        None => s.to_owned(),
    }
}

/// ID3 version 1's genres, by number.
pub(crate) const GENRES: &[&str] = &[
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "Alternative Rock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
];

/// UTF-8 read as Latin-1 and stored so — `GÃ¼lben` for `Gülben` — as it was.
fn utf8_twice(s: &str) -> Option<String> {
    if s.is_ascii() {
        return None;
    }
    let bytes = s
        .chars()
        .map(|c| match u32::from(c) {
            n @ 0..=0xFF => Some(n as u8),
            _ => C1
                .iter()
                .position(|&x| x == c && x != U)
                .map(|i| 0x80 + i as u8),
        })
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_that_went_through_latin_1_is_mended() {
        assert_eq!(mend(&single(b"\xDEark\xFD")), "Şarkı");
        assert_eq!(mend("UMRUMDA DEÐÝL"), "UMRUMDA DEĞİL");
        assert_eq!(mend("Yanmýþým Sönmüþüm"), "Yanmışım Sönmüşüm");
        assert_eq!(mend("Guðmundsdóttir"), "Guðmundsdóttir");
        assert_eq!(mend("Nový čas"), "Nový čas");
        assert_eq!(mend("GÃ¼lben & OÄ\u{9f}uzhan"), "Gülben & Oğuzhan");
        assert_eq!(mend("Ã¼"), "ü");
        assert_eq!(mend("Café"), "Café");
        assert_eq!(single("Şarkı".as_bytes()), "Şarkı");
        assert_eq!(single(b"caf\xE9 \x93x\x94"), "café “x”");
    }

    #[test]
    fn utf_16_follows_its_mark() {
        assert_eq!(id3(1, b"\xFF\xFEa\0b\0"), "ab");
        assert_eq!(id3(1, b"\xFE\xFF\0a\0b"), "ab");
        assert_eq!(id3(2, b"\0a"), "a");
        assert_eq!(
            id3(1, b"\xFF\xFEa\0\0\0\xFE\xFF\0b"),
            "a\0b",
            "a second mark, after a NUL"
        );
    }

    #[test]
    fn bytes_widened_as_signed_are_read_as_bytes() {
        // "Vurmuş Yüreğime" as one writer stored it: 0xFE as 0xFFFE.
        let units: Vec<u8> = [
            0x56, 0x75, 0x72, 0x6D, 0x75, 0xFFFE, 0x20, 0x59, 0xFFFC, 0x72, 0x65, 0xFFF0, 0x69,
        ]
        .iter()
        .flat_map(|u: &u16| u.to_le_bytes())
        .collect();
        assert_eq!(
            mend(&utf16(&[&[0xFF, 0xFE][..], &units].concat(), false)),
            "Vurmuş Yüreği"
        );
    }

    #[test]
    fn a_genre_by_number_is_named() {
        assert_eq!(genre("(17)"), "Rock");
        assert_eq!(genre("13"), "Pop");
        assert_eq!(genre("(17)Indie"), "Indie");
        assert_eq!(genre("Türkü"), "Türkü");
        assert_eq!(genre("(999)"), "(999)");
    }
}
