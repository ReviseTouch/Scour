//! How a disk is spoken of, by the names the wire gives its kind and state:
//! one wording for every face, and English msgids for `scour-i18n`; and the
//! place lens's tiles and strip, from the `volumes` and `sources` answers.

mod strip;
mod tiles;
pub use strip::*;
pub use tiles::*;

/// Every kind the wire names, for a face that builds its table up front.
pub const KINDS: [&str; 5] = ["system", "fixed", "removable", "network", "optical"];

/// Every state the wire names.
pub const STATES: [&str; 7] = [
    "auto",
    "chosen",
    "configured",
    "off",
    "asking",
    "later",
    "manual",
];

/// What kind of disk it is.
pub fn kind(token: &str) -> &'static str {
    match token {
        "system" => "system disk",
        "removable" => "plugged in",
        "network" => "on the network",
        "optical" => "CD or DVD",
        _ => "built in",
    }
}

/// Whether it is indexed, and who decided.
pub fn state(token: &str) -> &'static str {
    match token {
        "auto" => "indexed",
        "chosen" => "indexed, chosen",
        "configured" => "set in config.toml",
        "off" => "left out",
        "asking" => "waiting for an answer",
        "later" => "not now",
        _ => "not indexed",
    }
}

/// [`state`] for a disk that something on is a source of its own, `some`: one
/// not indexed as a whole is then not one with nothing indexed.
pub fn state_with(token: &str, some: bool) -> &'static str {
    if token == "manual" && some {
        Shown::Partly.label()
    } else {
        state(token)
    }
}

/// The question a newly found disk is asked with; `{name}` is its name.
pub fn question(kind: &str) -> &'static str {
    match kind {
        "network" => "{name} is on the network. Index it too?",
        _ => "{name} was plugged in. Index it too?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_the_wire_uses_has_its_own_words() {
        let mut seen: Vec<&str> = KINDS.iter().map(|k| kind(k)).collect();
        seen.dedup();
        assert_eq!(seen.len(), KINDS.len());
        let mut seen: Vec<&str> = STATES.iter().map(|s| state(s)).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), STATES.len());
        assert_eq!(state_with("manual", true), "some folders indexed");
        assert_eq!(state_with("manual", false), state("manual"));
        assert_eq!(state_with("off", true), state("off"));
    }
}
