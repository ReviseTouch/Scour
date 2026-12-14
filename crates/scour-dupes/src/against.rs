//! One file held against the others of its size: the question a row asks,
//! where [`find`](crate::find) asks it of a whole disk.

use super::find::{EDGE, edges, identical, identity, regular_len};
use std::path::{Path, PathBuf};

/// What one file is to another of the same size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The same file under another name, a hard link: deleting it gives back
    /// nothing, and it is not a copy.
    Linked,
    /// Read end to end and compared: the same bytes.
    Same,
    /// The first and last four kilobytes agree, and the budget stopped before
    /// the rest. Likely, not proven.
    Ends,
    /// They differ, or the other is no longer the size it was indexed at.
    Differs,
    /// One of the two could not be opened or read.
    Unreadable,
    /// The budget ran out before this one was reached.
    Unread,
}

impl Verdict {
    /// A stable word for a wire format or a message id.
    pub fn token(self) -> &'static str {
        match self {
            Verdict::Linked => "linked",
            Verdict::Same => "same",
            Verdict::Ends => "ends",
            Verdict::Differs => "differs",
            Verdict::Unreadable => "unreadable",
            Verdict::Unread => "unread",
        }
    }

    /// The word back, for a reader of the wire; an unknown word is unread.
    pub fn from_token(token: &str) -> Verdict {
        match token {
            "linked" => Verdict::Linked,
            "same" => Verdict::Same,
            "ends" => Verdict::Ends,
            "differs" => Verdict::Differs,
            "unreadable" => Verdict::Unreadable,
            _ => Verdict::Unread,
        }
    }
}

/// Each of `others` held against `one`, and how many bytes that read. The ends
/// first, where nearly every differing pair differs; the whole only for a pair
/// whose ends agree and that the budget still covers, two files' worth.
pub fn against(one: &str, others: &[String], budget: u64) -> (Vec<Verdict>, u64) {
    let others_os: Vec<PathBuf> = others.iter().map(PathBuf::from).collect();
    against_paths(Path::new(one), &others_os, budget)
}

/// [`against`] over native [`Path`] values so non-UTF-8 filenames compare cleanly.
pub fn against_paths(one: &Path, others: &[PathBuf], budget: u64) -> (Vec<Verdict>, u64) {
    let all = |v| (vec![v; others.len()], 0);
    let Ok(size) = regular_len(one) else {
        return all(Verdict::Unreadable);
    };
    let me = identity(one);
    let mut read = 0u64;
    let mut mine = None;
    let mut out = Vec::with_capacity(others.len());
    for other in others {
        let path = other.as_path();
        if me.is_some() && identity(path) == me {
            out.push(Verdict::Linked);
            continue;
        }
        match regular_len(path) {
            Ok(len) if len != size => {
                out.push(Verdict::Differs);
                continue;
            }
            Ok(_) => {}
            Err(_) => {
                out.push(Verdict::Unreadable);
                continue;
            }
        }
        let ends = size.min(2 * EDGE);
        if read.saturating_add(ends * if mine.is_none() { 2 } else { 1 }) > budget {
            out.push(Verdict::Unread);
            continue;
        }
        let ours = match mine {
            Some(mark) => mark,
            None => match edges(one, size) {
                Ok((mark, n)) => {
                    read += n;
                    mine = Some(mark);
                    mark
                }
                Err(_) => {
                    out.push(Verdict::Unreadable);
                    continue;
                }
            },
        };
        let theirs = match edges(path, size) {
            Ok((mark, n)) => {
                read += n;
                mark
            }
            Err(_) => {
                out.push(Verdict::Unreadable);
                continue;
            }
        };
        if theirs != ours {
            out.push(Verdict::Differs);
            continue;
        }
        // Compared even when the ends were the whole file: the mark is a digest,
        // and this decides what somebody deletes.
        if read.saturating_add(size * 2) > budget {
            out.push(Verdict::Ends);
            continue;
        }
        out.push(match identical(one, path) {
            Ok(true) => Verdict::Same,
            Ok(false) => Verdict::Differs,
            Err(_) => Verdict::Unreadable,
        });
        read += size * 2;
    }
    (out, read)
}
