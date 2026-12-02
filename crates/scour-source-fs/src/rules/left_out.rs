//! Which folders the rules keep out of one folder, and by which rule: what an
//! answer about that folder is missing. The judgement is [`Rules::excludes`],
//! asked of each ancestor in turn, as a walk meets them.

use super::{Rules, lower_components, under};
use scour_core::{LeftOut, ScanOptions};

impl Rules {
    /// The rule keeping this folder out of the index, or `None` when a walk
    /// reaches it and takes it.
    pub fn rule_for(&self, path: &str) -> Option<String> {
        let path = path.trim_end_matches('/');
        let cuts = path.match_indices('/').map(|(i, _)| i).chain([path.len()]);
        for end in cuts {
            let at = &path[..end];
            let name = at.rsplit('/').next().unwrap_or(at);
            if name.is_empty() || !self.excludes(at, name, true) {
                continue;
            }
            // A walk still enters an excluded folder an allow rule reaches into.
            if end == path.len() || !self.may_contain_allowed(at) {
                return Some(self.named(at));
            }
        }
        None
    }

    /// Does an allow rule keep something of this left-out folder? Never of a
    /// denied one: the walk goes in after the name and takes nothing.
    pub fn keeps_part_of(&self, at: &str) -> bool {
        !self.deny.iter().any(|d| under(at, d)) && self.may_contain_allowed(at)
    }

    /// Which rule refused `at`, in the order [`Rules::excludes`] tries them.
    fn named(&self, at: &str) -> String {
        if let Some(place) = self.deny.iter().chain(&self.paths).find(|p| under(at, p)) {
            return place.clone();
        }
        let comps = lower_components(at);
        if let Some(name) = comps.iter().find(|c| self.dirs.contains(*c)) {
            return name.clone();
        }
        self.dir_seqs
            .iter()
            .find(|rule| !rule.is_empty() && comps.windows(rule.len()).any(|w| w == &rule[..]))
            .map(|rule| rule.join("/"))
            .unwrap_or_default()
    }
}

/// See [`scour_core::Source::left_out`]. `is_dir` is the one question put to the
/// disk, once a rule — so a folder spelt in another case than its rule is missed
/// where case matters. Other sources' roots come back too: the caller owns those.
pub fn left_out(opts: &ScanOptions, path: &str, is_dir: impl Fn(&str) -> bool) -> Vec<LeftOut> {
    let rules = Rules::from_options(opts);
    let path = path.trim_end_matches('/');
    let found = |at: &str| {
        rules.rule_for(at).map(|rule| LeftOut {
            path: at.to_owned(),
            rule,
            partly: rules.keeps_part_of(at),
        })
    };
    if let Some(itself) = found(path) {
        return vec![itself];
    }
    let mut out = Vec::new();
    for name in &opts.exclude_dirs {
        let name = name.trim_matches('/');
        // As written first: lower case is how the rule is kept, not how the folder is.
        let spellings = [
            format!("{path}/{name}"),
            format!("{path}/{}", name.to_lowercase()),
        ];
        if let Some(at) = spellings.iter().find(|at| is_dir(at)) {
            out.extend(found(at));
        }
    }
    for place in opts.exclude_paths.iter().chain(&opts.deny) {
        let place = crate::path::normalise(place);
        let place = place.trim_end_matches('/');
        if place != path && under(place, path) && is_dir(place) {
            out.extend(found(place));
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}
