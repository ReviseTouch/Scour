//! Languages as two letters, where a file names them with three.

/// ISO 639-2, bibliographic and terminological, to 639-1: the languages films
/// are subtitled in most.
const PAIRS: &[(&str, &str)] = &[
    ("alb", "sq"),
    ("ara", "ar"),
    ("arm", "hy"),
    ("aze", "az"),
    ("baq", "eu"),
    ("ben", "bn"),
    ("bos", "bs"),
    ("bul", "bg"),
    ("cat", "ca"),
    ("ces", "cs"),
    ("chi", "zh"),
    ("cze", "cs"),
    ("dan", "da"),
    ("deu", "de"),
    ("dut", "nl"),
    ("ell", "el"),
    ("eng", "en"),
    ("est", "et"),
    ("eus", "eu"),
    ("fas", "fa"),
    ("fin", "fi"),
    ("fra", "fr"),
    ("fre", "fr"),
    ("geo", "ka"),
    ("ger", "de"),
    ("glg", "gl"),
    ("gre", "el"),
    ("heb", "he"),
    ("hin", "hi"),
    ("hrv", "hr"),
    ("hun", "hu"),
    ("hye", "hy"),
    ("ice", "is"),
    ("ind", "id"),
    ("isl", "is"),
    ("ita", "it"),
    ("jpn", "ja"),
    ("kat", "ka"),
    ("kor", "ko"),
    ("kur", "ku"),
    ("lav", "lv"),
    ("lit", "lt"),
    ("mac", "mk"),
    ("may", "ms"),
    ("mkd", "mk"),
    ("msa", "ms"),
    ("nld", "nl"),
    ("nob", "nb"),
    ("nno", "nn"),
    ("nor", "no"),
    ("per", "fa"),
    ("pol", "pl"),
    ("por", "pt"),
    ("ron", "ro"),
    ("rum", "ro"),
    ("rus", "ru"),
    ("slk", "sk"),
    ("slo", "sk"),
    ("slv", "sl"),
    ("spa", "es"),
    ("sqi", "sq"),
    ("srp", "sr"),
    ("swe", "sv"),
    ("tam", "ta"),
    ("tel", "te"),
    ("tha", "th"),
    ("tur", "tr"),
    ("ukr", "uk"),
    ("urd", "ur"),
    ("vie", "vi"),
    ("zho", "zh"),
];

/// `tur`, `tr`, `tr-TR` → `tr`; `None` for the codes that say "undetermined".
pub(crate) fn short(code: &str) -> Option<String> {
    let lower = code.trim().to_ascii_lowercase();
    let primary = lower.split(['-', '_']).next().unwrap_or("");
    if primary.is_empty() || matches!(primary, "und" | "zxx" | "mis" | "mul" | "qaa") {
        return None;
    }
    let two = PAIRS
        .iter()
        .find(|(three, _)| *three == primary)
        .map(|(_, two)| *two);
    Some(two.unwrap_or(primary).to_owned())
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn three_letters_become_two() {
        assert_eq!(short("tur").as_deref(), Some("tr"));
        assert_eq!(short("ger").as_deref(), Some("de"));
        assert_eq!(short("pt-BR").as_deref(), Some("pt"));
        assert_eq!(short("und"), None);
        assert_eq!(short("xyz").as_deref(), Some("xyz"));
    }
}
