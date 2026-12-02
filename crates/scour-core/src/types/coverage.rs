//! How much of a folder the index holds, so an answer about the folder can say
//! what it is missing instead of reporting it as nothing.

use serde::{Deserialize, Serialize};

/// A folder the index was told to leave out, and the rule that says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub path: String,
    /// A name, a sequence of names or a path, folded: `.cache`, `.git/objects`.
    pub rule: String,
    /// An allow rule reaches into it: that part is indexed, the rest is not.
    #[serde(default)]
    pub partly: bool,
}

/// What the index holds of one folder. Everything a `usage` of the same folder
/// counted is in the index; this is the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// The folder is inside an indexed root.
    pub held: bool,
    /// When it is not: the indexed roots at or below it. None — nothing of it is indexed.
    #[serde(default)]
    pub roots: Vec<String>,
    /// The folder itself is left out: every number about it is zero and means nothing.
    #[serde(default)]
    pub scope: Option<LeftOut>,
    /// Left-out folders found inside it by name. Not a walk: deeper ones are in `names`.
    #[serde(default)]
    pub inside: Vec<LeftOut>,
    /// Folder names left out wherever they sit, so at any depth below as well.
    #[serde(default)]
    pub names: Vec<String>,
}
