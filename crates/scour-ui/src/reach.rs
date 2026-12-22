//! Whose files a search shows: the words of the switch every face has, and of
//! what it leaves out.

/// The two halves of the switch: somebody's own files first.
pub const WORDS: [&str; 2] = ["My files", "Whole system"];

/// What each half means, for whoever asks.
pub const NOTES: [&str; 2] = [
    "Your own files: without the system's, programs' and caches' files, or what builds leave",
    "Everything in the index, the system's files too",
];

/// The same choice in the settings.
pub const NOTE: &str = "My files leaves out what the system, programs, caches and builds keep for themselves. Everything stays in the index, and one press shows it.";

/// Where a list of one's own files is empty and the whole system's is not.
pub const SAID: &str = "None of your files; {n} in the whole system.";

/// How many: `15`, or `1,000+` where the count stopped.
pub fn count(total: u64, capped: bool, grouped: impl Fn(u64) -> String) -> String {
    grouped(total) + if capped { "+" } else { "" }
}

/// Beside `Whole system`, how many more it holds; empty for none.
pub fn more(total: u64, capped: bool, grouped: impl Fn(u64) -> String) -> String {
    match (total, capped) {
        (0, _) => String::new(),
        (_, true) => count(total, capped, grouped),
        _ => format!("+{}", grouped(total)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_that_stopped_has_one_sign_and_none_is_nothing() {
        let plain = |n: u64| n.to_string();
        assert_eq!(more(0, false, plain), "");
        assert_eq!(more(15, false, plain), "+15");
        assert_eq!(more(1000, true, plain), "1000+");
        assert_eq!(count(15, false, plain), "15");
    }
}
