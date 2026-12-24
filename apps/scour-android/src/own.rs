//! What the person made of the applications, from an app's sheet: hidden,
//! renamed, tagged, pinned to the strip, kept out of the history. One line a
//! choice in `apps.tsv` beside the settings, an app named by its id.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Own {
    /// Not in the strip, the list or `app:`; only in the settings' list.
    pub hidden: Vec<String>,
    /// The name it is shown and found by; its own name still finds it.
    pub names: HashMap<String, String>,
    /// Words `tag:` finds it by, folded.
    pub tags: HashMap<String, Vec<String>>,
    /// First in the strip while nothing is typed, in the order pinned.
    pub pinned: Vec<String>,
    /// Its starts are not counted: the history never shows it.
    pub unrecorded: Vec<String>,
}

impl Own {
    pub fn load(home: &Path) -> Own {
        std::fs::read_to_string(file(home))
            .map(|text| Own::parse(&text))
            .unwrap_or_default()
    }

    /// The choices `apps.tsv`'s lines give; a line not understood is passed.
    pub fn parse(text: &str) -> Own {
        let mut own = Own::default();
        for line in text.lines() {
            let mut f = line.split('\t');
            let (Some(kind), Some(id)) = (f.next(), f.next()) else {
                continue;
            };
            let id = id.to_owned();
            let value = f.next().unwrap_or_default();
            match kind {
                "hide" => own.hidden.push(id),
                "pin" => own.pinned.push(id),
                "quiet" => own.unrecorded.push(id),
                "name" if !value.is_empty() => {
                    own.names.insert(id, value.to_owned());
                }
                "tag" if !value.is_empty() => {
                    own.tags.entry(id).or_default().push(value.to_owned())
                }
                _ => {}
            }
        }
        own
    }

    pub fn save(&self, home: &Path) {
        let part = file(home).with_extension("part");
        let _ = std::fs::create_dir_all(home);
        if std::fs::write(&part, self.text()).is_ok() {
            let _ = std::fs::rename(part, file(home));
        }
    }

    /// As `save` writes them, a choice a line.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut line = |kind: &str, id: &str, value: &str| {
            text.push_str(kind);
            text.push('\t');
            text.push_str(id);
            if !value.is_empty() {
                text.push('\t');
                text.push_str(value);
            }
            text.push('\n');
        };
        for id in &self.hidden {
            line("hide", id, "");
        }
        for id in &self.pinned {
            line("pin", id, "");
        }
        for id in &self.unrecorded {
            line("quiet", id, "");
        }
        let mut names: Vec<_> = self.names.iter().collect();
        names.sort();
        for (id, name) in names {
            line("name", id, name);
        }
        let mut tags: Vec<_> = self.tags.iter().collect();
        tags.sort();
        for (id, words) in tags {
            for w in words {
                line("tag", id, w);
            }
        }
        text
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden.iter().any(|h| h == id)
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.iter().any(|p| p == id)
    }

    pub fn is_unrecorded(&self, id: &str) -> bool {
        self.unrecorded.iter().any(|u| u == id)
    }

    /// In the list when not, out of it when so.
    pub fn flip(list: &mut Vec<String>, id: &str) {
        if let Some(at) = list.iter().position(|x| x == id) {
            list.remove(at);
        } else {
            list.push(id.to_owned());
        }
    }

    /// The name given, or none when `name` is empty or its own.
    pub fn rename(&mut self, id: &str, name: &str, own_name: &str) {
        let name = one_line(name);
        if name.is_empty() || name == own_name {
            self.names.remove(id);
        } else {
            self.names.insert(id.to_owned(), name);
        }
    }

    /// The tags as typed: words apart, commas or spaces between them,
    /// folded, each once.
    pub fn tag(&mut self, id: &str, typed: &str) {
        let mut words: Vec<String> = Vec::new();
        for w in typed
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(tag_word)
            .filter(|w| !w.is_empty())
        {
            if !words.contains(&w) {
                words.push(w);
            }
        }
        if words.is_empty() {
            self.tags.remove(id);
        } else {
            self.tags.insert(id.to_owned(), words);
        }
    }

    /// Every tag given, each once, in the reader's order.
    pub fn every_tag(&self) -> Vec<String> {
        let mut all: Vec<String> = self.tags.values().flatten().cloned().collect();
        all.sort();
        all.dedup();
        all
    }
}

/// A tag as it is kept and asked: folded as a name is, `tag:` aside.
pub(crate) fn tag_word(w: &str) -> String {
    scour_ui::apps::fold(w.trim().trim_start_matches('#'))
}

/// The `tag:` and `etiket:` words a query asks for, and the rest of it.
pub(crate) fn tags_asked(query: &str) -> (Vec<String>, Vec<String>) {
    let mut tags = Vec::new();
    let mut rest = Vec::new();
    for word in query.split_whitespace() {
        let lower = scour_ui::apps::fold(word);
        let value = lower
            .strip_prefix("tag:")
            .or_else(|| lower.strip_prefix("etiket:"));
        match value {
            Some(v) => {
                let v = tag_word(v);
                if !v.is_empty() {
                    tags.push(v);
                } else {
                    // `tag:` alone asks for every tagged app.
                    tags.push(String::new());
                }
            }
            None => rest.push(lower),
        }
    }
    (tags, rest)
}

/// No tab or line break, which the file is cut by.
fn one_line(s: &str) -> String {
    s.split(['\t', '\n', '\r'])
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

fn file(home: &Path) -> PathBuf {
    home.join("apps.tsv")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_is_kept_and_read_back() {
        let home = std::env::temp_dir().join(format!("scour-own-{}", std::process::id()));
        let mut own = Own::default();
        Own::flip(&mut own.hidden, "a/.A");
        Own::flip(&mut own.pinned, "b/.B");
        Own::flip(&mut own.pinned, "c/.C");
        Own::flip(&mut own.unrecorded, "d/.D");
        own.rename("b/.B", "Bankam\twith a tab", "Bank");
        own.tag("b/.B", "Banka, #iş  banka");
        own.save(&home);
        let back = Own::load(&home);
        assert_eq!(back, own);
        assert_eq!(back.names["b/.B"], "Bankam with a tab");
        assert_eq!(back.tags["b/.B"], ["banka", "iş"]);
        assert_eq!(back.pinned, ["b/.B", "c/.C"]);
        // A second flip takes it out; its own name or none forgets the name.
        let mut again = back.clone();
        Own::flip(&mut again.pinned, "b/.B");
        again.rename("b/.B", "Bank", "Bank");
        again.tag("b/.B", " , ");
        assert_eq!(again.pinned, ["c/.C"]);
        assert!(again.names.is_empty() && again.tags.is_empty());
        let _ = std::fs::remove_file(file(&home));
        let _ = std::fs::remove_dir(&home);
    }

    #[test]
    fn a_tag_is_asked_in_either_language() {
        assert_eq!(
            tags_asked("tag:Banka bul"),
            (vec!["banka".to_owned()], vec!["bul".to_owned()])
        );
        assert_eq!(tags_asked("ETİKET:iş").0, ["iş"]);
        assert_eq!(tags_asked("tag:").0, [""]);
        assert!(tags_asked("banka").0.is_empty());
    }
}
