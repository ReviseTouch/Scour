//! What the preview says of the files that share its file's size: the
//! heading, each file's verdict in a word or two, and the order a read list
//! is shown in. Msgids, so every face says one thing; the catalogue
//! translates them. The page keeps the same two tables in `130-peek.js`.

/// Lines the preview lists; the rest are counted under them.
pub const SHOWN: usize = 8;

pub const ONE_OTHER: &str = "1 other file of this size";
pub const OTHERS: &str = "{n} other files of this size";
pub const MORE: &str = "and {n} more";
pub const COMPARE: &str = "Compare";
pub const COMPARING: &str = "Comparing…";
pub const COMPARED: &str = "Compared";

/// The heading's msgid, for this many other files.
pub fn head(others: u64) -> &'static str {
    match others {
        1 => ONE_OTHER,
        _ => OTHERS,
    }
}

/// What a file is to the one previewed; nothing before the files are read.
pub fn said(verdict: &str) -> Option<&'static str> {
    Some(match verdict {
        "same" => "same",
        "linked" => "same file (link)",
        "ends" => "same ends",
        "differs" => "different",
        "unreadable" => "unreadable",
        "unread" => "not read",
        _ => return None,
    })
}

/// The order a read list is shown in: what is the same first.
pub fn rank(verdict: &str) -> u8 {
    match verdict {
        "same" => 0,
        "ends" => 1,
        "linked" => 2,
        "unread" => 3,
        "differs" => 4,
        "unreadable" => 5,
        _ => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_verdict_has_a_word_and_a_place() {
        let tokens = ["same", "ends", "linked", "unread", "differs", "unreadable"];
        for (at, token) in tokens.iter().enumerate() {
            assert!(said(token).is_some(), "{token}");
            assert_eq!(rank(token) as usize, at, "{token}");
        }
        assert_eq!(said(""), None);
        assert_eq!(rank(""), 6);
        assert_eq!(head(1), ONE_OTHER);
        assert_eq!(head(0), OTHERS);
        assert_eq!(head(7), OTHERS);
    }
}
