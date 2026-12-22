//! Scour's own words in a document — a table's labels, what a reader found —
//! apart from the file's: a face says these in its reader's language.

use serde::{Deserialize, Serialize};

use crate::{Block, Flow, Para};

/// The English a run was written from, `{}` where each of `with` goes: the
/// key a catalogue knows it by. The run's text is the same, filled in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub msgid: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
}

impl Said {
    pub fn new(msgid: &str) -> Said {
        Said {
            msgid: msgid.to_owned(),
            with: Vec::new(),
        }
    }

    /// The next `{}` filled with `value`.
    pub fn with(mut self, value: impl ToString) -> Said {
        self.with.push(value.to_string());
        self
    }

    /// `pattern` with what goes in it: the msgid itself, or its translation.
    pub fn filled(&self, pattern: &str) -> String {
        let mut parts = pattern.split("{}");
        let mut out = parts.next().unwrap_or("").to_owned();
        let mut with = self.with.iter();
        for part in parts {
            out.push_str(with.next().map_or("", String::as_str));
            out.push_str(part);
        }
        out
    }

    pub fn english(&self) -> String {
        self.filled(&self.msgid)
    }
}

impl Flow {
    /// Scour's own words said through `catalogue`; the file's are left alone.
    pub fn say(&mut self, catalogue: &dyn Fn(&str) -> String) {
        say_all(&mut self.blocks, catalogue);
    }
}

fn say_all(blocks: &mut [Block], catalogue: &dyn Fn(&str) -> String) {
    for block in blocks {
        match block {
            Block::Para(p) => say_para(p, catalogue),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .flat_map(|c| &mut c.paras)
                .for_each(|p| say_para(p, catalogue)),
            Block::Slide(s) => say_all(&mut s.blocks, catalogue),
            Block::Picture(_) | Block::Break | Block::Sheet(_) => {}
        }
    }
}

fn say_para(p: &mut Para, catalogue: &dyn Fn(&str) -> String) {
    for run in &mut p.runs {
        if let Some(said) = &run.said {
            run.text = said.filled(&catalogue(&said.msgid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Run;

    #[test]
    fn scours_words_are_said_and_the_files_are_not() {
        let ours = Said::new("And {} more of {}").with(3).with("a{}b");
        let para = |said: Option<Said>, text: &str| {
            Block::Para(Para {
                runs: vec![Run {
                    text: text.into(),
                    said,
                    ..Run::default()
                }],
                ..Para::default()
            })
        };
        let mut flow = Flow {
            blocks: vec![
                para(Some(ours.clone()), &ours.english()),
                para(None, "And {} more of {}"),
            ],
            cut: false,
        };
        assert_eq!(flow.text(), "And 3 more of a{}b\nAnd {} more of {}\n");
        flow.say(&|m| m.replace("And {} more of {}", "{} tane daha: {}"));
        assert_eq!(flow.text(), "3 tane daha: a{}b\nAnd {} more of {}\n");
        // A translation that lost a place says what it can.
        flow.say(&|_| "yalnız {}".into());
        assert!(flow.text().starts_with("yalnız 3\n"));
    }
}
