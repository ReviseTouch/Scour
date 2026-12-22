//! Reading every source's pulse without waiting on a disk that does not answer.

use super::*;
use crossbeam_channel::Receiver;

/// How long one pulse may take: it is a microsecond on a disk that works.
const PULSE_WAIT: Duration = Duration::from_secs(1);

/// A thread that reads pulses, one asked for at a time.
struct Asker {
    ask: Sender<usize>,
    told: Receiver<Option<u64>>,
}

impl Asker {
    fn new(sources: Vec<Arc<dyn Source>>) -> Asker {
        let (ask, asked) = unbounded::<usize>();
        let (tell, told) = unbounded();
        let _ = std::thread::Builder::new()
            .name("scour-pulse".into())
            .spawn(move || {
                for i in asked {
                    if tell.send(sources[i].pulse()).is_err() {
                        return;
                    }
                }
            });
        Asker { ask, told }
    }
}

/// The last reading of every source, and who is still waiting for one.
pub(super) struct Pulse {
    sources: Vec<Arc<dyn Source>>,
    asker: Option<Asker>,
    last: Vec<Option<u64>>,
    /// The asker left waiting in this source's reading, when there is one.
    waiting: Vec<Option<Asker>>,
}

impl Pulse {
    pub(super) fn new(sources: &[Arc<dyn Source>]) -> Pulse {
        Pulse {
            sources: sources.to_vec(),
            asker: None,
            last: vec![None; sources.len()],
            waiting: sources.iter().map(|_| None).collect(),
        }
    }

    /// Every source's reading; the last known for one that does not answer, which
    /// says that nothing moved and asks for no walk of it.
    pub(super) fn read(&mut self, wait: Duration) -> Vec<Option<u64>> {
        for i in 0..self.sources.len() {
            if let Some(asker) = &self.waiting[i] {
                let Ok(reading) = asker.told.try_recv() else {
                    continue;
                };
                self.last[i] = reading;
                self.waiting[i] = None;
                continue;
            }
            let asker = self
                .asker
                .get_or_insert_with(|| Asker::new(self.sources.clone()));
            let asked = asker.ask.send(i);
            match asker.told.recv_timeout(wait) {
                Ok(reading) if asked.is_ok() => self.last[i] = reading,
                _ => self.waiting[i] = self.asker.take(),
            }
        }
        self.last.clone()
    }

    pub(super) fn read_all(&mut self) -> Vec<Option<u64>> {
        self.read(PULSE_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scour_core::{Caps, ChangeSink, Entry, EntryId, EntrySink, ScanReport, SourceId};

    #[derive(Debug)]
    struct Slow(Mutex<Option<std::time::Duration>>, u64);

    impl Source for Slow {
        fn id(&self) -> SourceId {
            SourceId(0)
        }
        fn describe(&self) -> scour_core::SourceInfo {
            unreachable!("a pulse asks nothing else")
        }
        fn caps(&self) -> Caps {
            Caps::empty()
        }
        fn pulse(&self) -> Option<u64> {
            let wait = self.0.lock().take();
            if let Some(wait) = wait {
                std::thread::sleep(wait);
            }
            Some(self.1)
        }
        fn scan(&self, _: &ScanOptions, _: &mut dyn EntrySink) -> Result<ScanReport> {
            Ok(ScanReport::default())
        }
        fn watch(&self, _: &ScanOptions, _: Box<dyn ChangeSink>) -> Result<Box<dyn WatchHandle>> {
            Err(Error::unsupported("watch"))
        }
        fn open(&self, _: &EntryId) -> Result<Box<dyn std::io::Read + Send>> {
            Err(Error::unsupported("open"))
        }
        fn stat(&self, path: &str) -> Result<Entry> {
            Err(Error::NotFound { path: path.into() })
        }
    }

    /// A disk that does not answer keeps its last reading and holds up no other;
    /// when it does answer, its reading counts again.
    #[test]
    fn a_disk_that_does_not_answer_holds_up_no_other() {
        let hung = Slow(Mutex::new(Some(Duration::from_millis(600))), 7);
        let sources: Vec<Arc<dyn Source>> =
            vec![Arc::new(hung), Arc::new(Slow(Mutex::new(None), 9))];
        let mut pulse = Pulse::new(&sources);
        let began = Instant::now();
        assert_eq!(pulse.read(Duration::from_millis(50)), [None, Some(9)]);
        assert!(began.elapsed() < Duration::from_millis(400));
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(pulse.read(Duration::from_millis(500)), [Some(7), Some(9)]);
    }
}
