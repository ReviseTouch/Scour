//! Pulses a source keeps across runs, [`Source::pulse_lasts`]: the reading
//! each one's last whole walk began at, written down once the index holds
//! what that walk found. A source whose pulse still reads that number at a
//! start has nothing a walk would find, and the start does not walk it: a
//! phone's storage was walked whole at every start and once a minute after,
//! to find nothing new 59 times in 60 (POCO, 7 December).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use scour_core::{Index, Source};

pub(super) struct Lasting {
    /// Where the readings are kept; nowhere, and nothing is skipped.
    file: Option<PathBuf>,
    /// Each source's name, the file's key: a position moves when sources do.
    names: Vec<String>,
    /// Per source: its pulse lasts.
    lasts: Vec<bool>,
    /// Per source: its pulse at this start read what its last kept walk
    /// began at, and the index holds rows of it.
    unchanged: Vec<bool>,
    /// Per source: the pulse at this start, for a source that is not walked.
    at_start: Vec<Option<u64>>,
    /// Per source: the reading the last whole, trusted walk began at — or,
    /// unchanged at the start, that start's.
    walked: Mutex<Vec<Option<u64>>>,
    /// What the file holds.
    written: Mutex<HashMap<String, u64>>,
}

impl Lasting {
    pub(super) fn new(
        file: Option<PathBuf>,
        sources: &[Arc<dyn Source>],
        index: &dyn Index,
    ) -> Lasting {
        let names: Vec<String> = sources.iter().map(|s| s.describe().name).collect();
        let lasts: Vec<bool> = sources.iter().map(|s| s.pulse_lasts()).collect();
        let written = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        let at_start: Vec<Option<u64>> = sources
            .iter()
            .zip(&lasts)
            .map(|(s, &lasts)| if lasts { s.pulse() } else { None })
            .collect();
        let unchanged: Vec<bool> = (0..sources.len())
            .map(|i| {
                file.is_some()
                    && at_start[i].is_some()
                    && written.get(&names[i]) == at_start[i].as_ref()
                    && !super::holds_nothing(index, &sources[i].describe().roots)
            })
            .collect();
        let walked = (0..sources.len())
            .map(|i| if unchanged[i] { at_start[i] } else { None })
            .collect();
        Lasting {
            file,
            names,
            lasts,
            unchanged,
            at_start,
            walked: Mutex::new(walked),
            written: Mutex::new(written),
        }
    }

    /// The source's pulse read what its last kept walk began at, at this start.
    pub(super) fn unchanged(&self, source: usize) -> bool {
        self.unchanged.get(source).copied().unwrap_or(false)
    }

    /// The reading a source not walked at this start goes on from, so a change
    /// between the start and the first tick is not taken for the baseline.
    pub(super) fn seed(&self, source: usize) -> Option<u64> {
        if self.unchanged(source) {
            self.at_start[source]
        } else {
            None
        }
    }

    /// Read before a whole walk of `source` begins: what it will vouch for.
    pub(super) fn before(&self, source: usize, src: &dyn Source) -> Option<u64> {
        if self.lasts.get(source).copied().unwrap_or(false) {
            src.pulse()
        } else {
            None
        }
    }

    /// A whole walk of `source` that began at `before` ended trusted.
    pub(super) fn walked(&self, source: usize, before: Option<u64>) {
        if let Some(b) = before
            && let Some(slot) = self.walked.lock().get_mut(source)
        {
            *slot = Some(b);
        }
    }

    /// The index has just been written with nothing staged behind it: every
    /// walk that ended is in it, and its reading may be kept.
    pub(super) fn index_written(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let now: HashMap<String, u64> = self
            .walked
            .lock()
            .iter()
            .zip(&self.names)
            .filter_map(|(v, name)| Some((name.clone(), (*v)?)))
            .collect();
        let mut written = self.written.lock();
        if now.is_empty() || *written == now {
            return;
        }
        let text = format(&now);
        let tmp = file.with_extension("tmp");
        let done = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&tmp, text))
            .and_then(|()| std::fs::rename(&tmp, file));
        match done {
            Ok(()) => *written = now,
            Err(e) => scour_core::note!("scourd: {} could not be written: {e}", file.display()),
        }
    }
}

/// `name<TAB>reading` a line. A name with a tab or a line break in it is not
/// kept: its source is walked at every start, as before.
fn format(readings: &HashMap<String, u64>) -> String {
    let mut lines: Vec<String> = readings
        .iter()
        .filter(|(name, _)| !name.contains(['\t', '\n', '\r']))
        .map(|(name, v)| format!("{name}\t{v}\n"))
        .collect();
    lines.sort();
    lines.concat()
}

fn parse(text: &str) -> HashMap<String, u64> {
    text.lines()
        .filter_map(|line| {
            let (name, v) = line.split_once('\t')?;
            Some((name.to_owned(), v.trim().parse().ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_read_back_as_written() {
        let readings: HashMap<String, u64> =
            [("phone".to_owned(), 223_709), ("card-1A2B".to_owned(), 4)].into();
        assert_eq!(parse(&format(&readings)), readings);
        assert_eq!(format(&readings), "card-1A2B\t4\nphone\t223709\n");
        // A line that does not read is that source walked, not a failed start.
        assert_eq!(parse("phone\tx\nbroken\n"), HashMap::new());
    }
}
