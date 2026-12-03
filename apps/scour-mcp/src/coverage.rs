//! Saying what an answer about a folder is not about. A folder the index was
//! told to leave out weighs `0 B` in it, and a model reads that as empty.

use scour_core::{Coverage, LeftOut};

/// How many folders one note names before it counts the rest.
const NAMED: usize = 12;
/// The same for rule names, which are a word each: cutting them hides `target`.
const RULES: usize = 48;

/// What stands in place of the numbers, when the index holds nothing of the
/// folder and every one of them would be zero.
pub fn instead(path: &str, c: &Coverage) -> Option<String> {
    if !c.held && c.roots.is_empty() {
        return Some(format!(
            "{path} is outside what is indexed, so nothing is known about it here. \
             Measure it with du; scour_sources lists what is indexed."
        ));
    }
    let out = c.scope.as_ref().filter(|l| !l.partly)?;
    Some(format!(
        "{} is not in the index: the rule `{}` leaves it out. Its size is not known \
         here, and 0 B would mean not looked at, not empty. Measure it with du.",
        out.path, out.rule
    ))
}

/// What follows the numbers: the parts of the folder they do not count.
pub fn after(c: &Coverage) -> String {
    let mut out = String::new();
    if !c.held && !c.roots.is_empty() {
        out.push_str(&format!(
            "\nOnly these parts of it are indexed, and the numbers are theirs alone: {}.\n",
            some(c.roots.iter().map(String::as_str), NAMED)
        ));
    }
    if let Some(l) = c.scope.as_ref().filter(|l| l.partly) {
        out.push_str(&format!(
            "\nOnly part of this folder is indexed: the rule `{}` leaves it out, and an \
             allow rule keeps what it names inside. The numbers are the kept part's.\n",
            l.rule
        ));
    }
    if !c.inside.is_empty() {
        out.push_str(
            "\nNOT weighed — a rule leaves these out of the index, so the numbers above \
             are without them:\n",
        );
        for l in c.inside.iter().take(NAMED) {
            out.push_str(&format!("  {}\n", row(l)));
        }
        if c.inside.len() > NAMED {
            out.push_str(&format!("  … and {} more\n", c.inside.len() - NAMED));
        }
        out.push_str("Measure them with du.\n");
    }
    let deeper = deeper(c);
    if !deeper.is_empty() {
        out.push('\n');
    }
    out + &deeper
}

/// The rules themselves, for the tool that says what is indexed.
pub fn everywhere(c: &Coverage) -> String {
    let mut out = deeper(c);
    if !c.inside.is_empty() {
        out.push_str(&format!(
            "Found under what is indexed, and left out: {}.\n",
            some(c.inside.iter().map(|l| l.path.as_str()), NAMED)
        ));
    }
    if !out.is_empty() {
        out.push_str("Nothing inside those is searched or weighed; use the shell for them.\n");
    }
    out
}

/// What the index has not caught up with: an answer given now is short of it.
pub fn behind(s: &scour_core::Status) -> String {
    if s.scanning {
        return format!(
            "\nA scan is running ({} seen so far), so these numbers are still growing.\n",
            s.scanned
        );
    }
    if s.pending == 0 {
        return String::new();
    }
    format!(
        "\n{} changes seen on the disk are not in these numbers yet; they arrive within \
         seconds.\n",
        s.pending
    )
}

/// The names that are left out at any depth, which no `stat` a rule can find.
fn deeper(c: &Coverage) -> String {
    if c.names.is_empty() {
        return String::new();
    }
    format!(
        "Folders with these names are left out wherever they sit, deeper down too: {}.\n",
        some(c.names.iter().map(String::as_str), RULES)
    )
}

fn row(l: &LeftOut) -> String {
    let part = if l.partly { ", kept in part" } else { "" };
    format!("{}  (rule `{}`{part})", l.path, l.rule)
}

/// A list a model can read in one line, cut where it stops being one.
fn some<'a>(all: impl ExactSizeIterator<Item = &'a str>, most: usize) -> String {
    let more = all.len().saturating_sub(most);
    let mut said = all.take(most).collect::<Vec<_>>().join(", ");
    if more > 0 {
        said.push_str(&format!(" and {more} more"));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(path: &str, rule: &str, partly: bool) -> LeftOut {
        LeftOut {
            path: path.into(),
            rule: rule.into(),
            partly,
        }
    }

    /// The defect this file exists for: `~/.cache` answered `0 B` and 121 GB went unseen.
    #[test]
    fn a_folder_the_index_leaves_out_is_never_answered_with_numbers() {
        let c = Coverage {
            held: true,
            scope: Some(out("/home/u/.cache", ".cache", false)),
            ..Default::default()
        };
        let said = instead("/home/u/.cache", &c).expect("no table");
        assert!(
            said.contains("not in the index") && said.contains("`.cache`"),
            "{said}"
        );
        assert!(
            said.contains("du"),
            "it should say what would measure it: {said}"
        );
    }

    #[test]
    fn a_folder_outside_every_root_says_so() {
        let said = instead("/root", &Coverage::default()).expect("no table");
        assert!(said.contains("/root is outside what is indexed"), "{said}");
    }

    #[test]
    fn a_folder_kept_in_part_keeps_its_numbers_and_says_they_are_partial() {
        let c = Coverage {
            held: true,
            scope: Some(out("/p/target", "target", true)),
            ..Default::default()
        };
        assert_eq!(instead("/p/target", &c), None, "the kept part was weighed");
        assert!(after(&c).contains("Only part of this folder is indexed"));
    }

    #[test]
    fn what_was_not_weighed_is_named_under_the_numbers() {
        let c = Coverage {
            held: true,
            inside: vec![
                out("/home/u/.cache", ".cache", false),
                out("/home/u/target", "target", true),
            ],
            names: vec![".cache".into(), "target".into()],
            ..Default::default()
        };
        assert_eq!(instead("/home/u", &c), None);
        let said = after(&c);
        assert!(said.contains("NOT weighed"), "{said}");
        assert!(said.contains("/home/u/.cache  (rule `.cache`)"), "{said}");
        assert!(said.contains("(rule `target`, kept in part)"), "{said}");
        assert!(said.contains("deeper down too: .cache, target."), "{said}");
    }

    #[test]
    fn a_folder_above_the_roots_says_which_parts_its_numbers_are_about() {
        let c = Coverage {
            roots: vec!["/home/u".into(), "/usr".into()],
            ..Default::default()
        };
        assert_eq!(instead("/", &c), None);
        assert!(after(&c).contains("Only these parts of it are indexed"));
        assert!(after(&c).contains("/home/u, /usr."));
    }

    #[test]
    fn a_folder_wholly_indexed_adds_nothing() {
        let c = Coverage {
            held: true,
            ..Default::default()
        };
        assert_eq!((instead("/home/u/a", &c), after(&c)), (None, String::new()));
    }

    #[test]
    fn an_index_that_is_behind_says_by_how_much() {
        let mut s = scour_core::Status::default();
        assert_eq!(behind(&s), "", "nothing waiting, nothing said");
        s.pending = 412;
        assert!(behind(&s).contains("412 changes"), "{}", behind(&s));
        (s.scanning, s.scanned) = (true, 9);
        assert!(behind(&s).contains("still growing"), "{}", behind(&s));
    }

    #[test]
    fn a_long_list_is_cut_and_counted() {
        let c = Coverage {
            held: true,
            inside: (0..NAMED + 3)
                .map(|i| out(&format!("/a/{i}"), "x", false))
                .collect(),
            ..Default::default()
        };
        assert!(after(&c).contains("… and 3 more"));
    }
}
